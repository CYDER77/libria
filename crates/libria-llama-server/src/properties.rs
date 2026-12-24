//! What the server says of itself once its model is loaded (`/props`): the
//! window it opened, the sampling it uses when a request chooses none, and
//! the levels of effort its model knows.

use libria_domain::{ReasoningEffort, SamplingSetting, SamplingValue, SettingSource};
use serde_json::Value;

/// The sampling settings LibrIA shows, as the server names them, in the
/// order to show them.
const SAMPLING: [(&str, SamplingSetting); 4] = [
    ("temperature", SamplingSetting::Temperature),
    ("top_k", SamplingSetting::TopK),
    ("top_p", SamplingSetting::TopP),
    ("min_p", SamplingSetting::MinP),
];

/// The size of the context window, in tokens.
pub(crate) fn context_size_in(properties: &Value) -> Option<u32> {
    let size = generation_settings(properties)?.get("n_ctx")?.as_u64()?;
    u32::try_from(size).ok()
}

/// The sampling the server uses by itself. It does not say where a value
/// comes from: those the model's file recommends are in `recommended`, the
/// others are llama.cpp's own.
pub(crate) fn sampling_in(
    properties: &Value,
    recommended: &[SamplingSetting],
) -> Vec<SamplingValue> {
    let Some(used) = generation_settings(properties).and_then(|settings| settings.get("params"))
    else {
        return Vec::new();
    };
    let values = SAMPLING.into_iter().filter_map(|(name, setting)| {
        Some(SamplingValue {
            setting,
            // Written with the digits of a 64-bit number: 0.95 is
            // 0.949999988079071 there.
            value: used.get(name)?.as_f64()? as f32,
            source: if recommended.contains(&setting) {
                SettingSource::Model
            } else {
                SettingSource::Default
            },
        })
    });
    values.collect()
}

/// A level of reasoning effort a model knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KnownEffort {
    pub(crate) effort: ReasoningEffort,
    /// What the server and the model's chat template call it.
    pub(crate) name: &'static str,
}

/// The names each level goes by, the first one known being used: Qwen3.8 has
/// no "high", and calls its hardest level "xhigh".
const EFFORT_NAMES: [(ReasoningEffort, &[&str]); 3] = [
    (ReasoningEffort::Low, &["low"]),
    (ReasoningEffort::Medium, &["medium"]),
    (ReasoningEffort::High, &["high", "xhigh"]),
];

/// The levels of reasoning effort the server found in the model's chat
/// template, the easiest first. Only those LibrIA offers: a template may know
/// others, such as "none" or "max".
pub(crate) fn efforts_in(properties: &Value) -> Vec<KnownEffort> {
    let found = properties
        .get("chat_template_caps")
        .and_then(|caps| caps.get("reasoning_effort_levels"))
        .and_then(Value::as_array);
    let is_known = |name: &&str| found.is_some_and(|levels| levels.iter().any(|it| it == name));
    EFFORT_NAMES
        .into_iter()
        .filter_map(|(effort, names)| {
            let name = names.iter().copied().find(is_known)?;
            Some(KnownEffort { effort, name })
        })
        .collect()
}

fn generation_settings(properties: &Value) -> Option<&Value> {
    properties.get("default_generation_settings")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn properties_that_say_nothing_tell_nothing() {
        for properties in [json!({}), json!({ "default_generation_settings": {} })] {
            assert_eq!(context_size_in(&properties), None);
            assert_eq!(sampling_in(&properties, &[]), []);
            assert_eq!(efforts_in(&properties), []);
        }
    }

    #[test]
    fn a_value_the_server_does_not_give_is_left_out() {
        let params = json!({ "temperature": 0.5, "top_k": null });
        let properties = json!({ "default_generation_settings": { "params": params } });

        assert_eq!(
            sampling_in(&properties, &[]),
            [SamplingValue {
                setting: SamplingSetting::Temperature,
                value: 0.5,
                source: SettingSource::Default,
            }]
        );
    }
}
