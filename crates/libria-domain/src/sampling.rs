use crate::{MaxTokens, ReplyChoices, Temperature, TopP};

/// A setting of how the model picks each token among those it finds likely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SamplingSetting {
    /// How random the pick is ([`Temperature`]).
    Temperature,
    /// How many of the likeliest tokens it picks from; 0 for all of them.
    TopK,
    /// The share of probability it picks from ([`TopP`]).
    TopP,
    /// The least probable token it may pick, compared with the likeliest.
    MinP,
}

/// Who chose the value of a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingSource {
    /// The user.
    User,
    /// The model's publisher, in the model's files.
    Model,
    /// No one: it is the engine's usual value.
    Default,
}

/// The value a setting has for a model, and who chose it.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SamplingValue {
    /// The setting.
    pub setting: SamplingSetting,
    /// Its value; a whole number for [`SamplingSetting::TopK`].
    pub value: f32,
    /// Who chose it.
    pub source: SettingSource,
}

/// How a model loaded runs: what LibrIA chose for it and this machine, and
/// what its files recommend.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelSettings {
    /// The context window opened for it, in tokens: the conversation and
    /// the reply.
    pub context_tokens: u32,
    /// The longest conversation it was trained to read, when it says.
    pub trained_tokens: Option<u32>,
    /// Whether it thinks before it answers.
    pub reasons: bool,
    /// Its sampling settings, one value each, in the order to show them.
    pub sampling: Vec<SamplingValue>,
}

impl ModelSettings {
    /// The longest reply the model may write, its reasoning included: what
    /// the user chose, or what suits its window.
    pub fn reply_tokens(&self, choices: &ReplyChoices) -> MaxTokens {
        choices
            .max_tokens
            .unwrap_or_else(|| MaxTokens::for_window(self.context_tokens, self.reasons))
    }

    /// The same settings, where what the user chose replaces what the model
    /// recommends and the engine's usual values.
    pub fn chosen_with(mut self, choices: &ReplyChoices) -> Self {
        for shown in &mut self.sampling {
            let chosen = match shown.setting {
                SamplingSetting::Temperature => choices.temperature.map(Temperature::value),
                SamplingSetting::TopP => choices.top_p.map(TopP::value),
                SamplingSetting::TopK | SamplingSetting::MinP => None,
            };
            if let Some(value) = chosen {
                shown.value = value;
                shown.source = SettingSource::User;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(setting: SamplingSetting, value: f32, source: SettingSource) -> SamplingValue {
        SamplingValue {
            setting,
            value,
            source,
        }
    }

    /// Qwen3.8 on a machine with little memory.
    fn qwen() -> ModelSettings {
        ModelSettings {
            context_tokens: 16_384,
            trained_tokens: Some(262_144),
            reasons: true,
            sampling: vec![
                value(SamplingSetting::Temperature, 1.0, SettingSource::Model),
                value(SamplingSetting::TopK, 20.0, SettingSource::Model),
                value(SamplingSetting::TopP, 0.95, SettingSource::Default),
            ],
        }
    }

    #[test]
    fn the_length_of_a_reply_follows_the_window_unless_the_user_chose_it() {
        let chosen = ReplyChoices {
            max_tokens: Some(MaxTokens::new(300).unwrap()),
            ..ReplyChoices::default()
        };

        assert_eq!(
            qwen().reply_tokens(&ReplyChoices::default()),
            MaxTokens::for_window(16_384, true)
        );
        assert_eq!(qwen().reply_tokens(&chosen).value(), 300);
    }

    #[test]
    fn a_value_the_user_chose_replaces_the_recommended_one() {
        let choices = ReplyChoices {
            temperature: Some(Temperature::new(0.25).unwrap()),
            top_p: Some(TopP::new(0.5).unwrap()),
            ..ReplyChoices::default()
        };

        assert_eq!(
            qwen().chosen_with(&choices).sampling,
            [
                value(SamplingSetting::Temperature, 0.25, SettingSource::User),
                value(SamplingSetting::TopK, 20.0, SettingSource::Model),
                value(SamplingSetting::TopP, 0.5, SettingSource::User),
            ]
        );
        assert_eq!(qwen().chosen_with(&ReplyChoices::default()), qwen());
    }
}
