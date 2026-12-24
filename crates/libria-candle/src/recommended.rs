use libria_application::ports::InferenceError;
use libria_domain::{SamplingSetting, SamplingValue, SettingSource, Temperature, TopP};
use serde_json::Value;

use crate::errors::failure;
use crate::folder::GENERATION_CONFIG;

/// The sampling a model's publisher recommends, in its
/// `generation_config.json`; `None` for what it does not say, or says out
/// of range. Only the settings this engine applies.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Recommended {
    pub(crate) temperature: Option<Temperature>,
    /// How many of the likeliest tokens to draw from.
    pub(crate) top_k: Option<u16>,
    pub(crate) top_p: Option<TopP>,
}

impl Recommended {
    /// What `generation_config`, the text of the file, recommends; nothing
    /// for a model without one.
    pub(crate) fn read(generation_config: Option<&str>) -> Result<Self, InferenceError> {
        let Some(json) = generation_config else {
            return Ok(Self::default());
        };
        let file: Value = serde_json::from_str(json)
            .map_err(|error| failure(&format!("{GENERATION_CONFIG} cannot be read"), error))?;
        let number = |name: &str| file.get(name)?.as_f64().map(|value| value as f32);
        let count = |name: &str| u16::try_from(file.get(name)?.as_u64()?).ok();
        Ok(Self {
            temperature: number("temperature").and_then(|value| Temperature::new(value).ok()),
            // 0 stands for all of them, as if nothing was said.
            top_k: count("top_k").filter(|count| *count > 0),
            top_p: number("top_p").and_then(|value| TopP::new(value).ok()),
        })
    }

    /// The sampling of a reply for which the user chose nothing, in the
    /// order to show it.
    pub(crate) fn values(&self) -> Vec<SamplingValue> {
        let temperature = self.temperature.map(Temperature::value);
        let top_k = self.top_k.map(f32::from);
        let top_p = self.top_p.map(TopP::value);
        let shown = |setting, recommended: Option<f32>, usual: f32| SamplingValue {
            setting,
            value: recommended.unwrap_or(usual),
            source: match recommended {
                Some(_) => SettingSource::Model,
                None => SettingSource::Default,
            },
        };
        let mut values = vec![shown(
            SamplingSetting::Temperature,
            temperature,
            Temperature::DEFAULT,
        )];
        // This engine has no usual count: it then draws from them all.
        values.extend(top_k.map(|count| shown(SamplingSetting::TopK, Some(count), count)));
        values.push(shown(SamplingSetting::TopP, top_p, TopP::DEFAULT));
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Recommended {
        Recommended::read(Some(json)).unwrap()
    }

    #[test]
    fn a_model_s_generation_config_recommends_its_sampling() {
        // Qwen2.5-0.5B-Instruct's.
        let config = r#"{"do_sample": true, "repetition_penalty": 1.1,
            "temperature": 0.7, "top_p": 0.8, "top_k": 20}"#;

        assert_eq!(
            read(config),
            Recommended {
                temperature: Some(Temperature::new(0.7).unwrap()),
                top_k: Some(20),
                top_p: Some(TopP::new(0.8).unwrap()),
            }
        );
    }

    #[test]
    fn what_the_file_does_not_say_or_says_out_of_range_is_not_recommended() {
        for config in [
            "{}",
            r#"{"temperature": null, "top_k": null, "top_p": null}"#,
            r#"{"temperature": "high", "top_k": 0, "top_p": 0}"#,
            r#"{"temperature": -1, "top_k": -1, "top_p": 1.5}"#,
        ] {
            assert_eq!(read(config), Recommended::default(), "{config}");
        }
        assert_eq!(Recommended::read(None), Ok(Recommended::default()));
    }

    #[test]
    fn a_file_that_is_not_json_is_an_engine_failure() {
        assert!(matches!(
            Recommended::read(Some("oops")),
            Err(InferenceError::EngineFailure(text)) if text.contains("generation_config.json")
        ));
    }

    #[test]
    fn each_value_shown_says_where_it_comes_from() {
        let value = |setting, value, source| SamplingValue {
            setting,
            value,
            source,
        };

        assert_eq!(
            read(r#"{"temperature": 0.5, "top_k": 20}"#).values(),
            [
                value(SamplingSetting::Temperature, 0.5, SettingSource::Model),
                value(SamplingSetting::TopK, 20.0, SettingSource::Model),
                value(SamplingSetting::TopP, 0.95, SettingSource::Default),
            ]
        );
        // Without a count of tokens to draw from, there is none to show.
        assert_eq!(
            Recommended::default().values(),
            [
                value(SamplingSetting::Temperature, 0.8, SettingSource::Default),
                value(SamplingSetting::TopP, 0.95, SettingSource::Default),
            ]
        );
    }
}
