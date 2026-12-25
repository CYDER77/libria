use std::collections::BTreeSet;

use libria_application::ports::InferenceError;
use serde::Deserialize;

use crate::errors::failure;
use crate::folder::{CONFIG, GENERATION_CONFIG};

/// The tokens that end a reply, in increasing order: those that the
/// model's `config.json` and its optional `generation_config.json` name,
/// and the end token of its tokenizer, `eos_token`. Each source may name
/// different ones (Qwen2.5 names its end of turn in the first and its end
/// of text too in the second), and the model may write any of them.
pub(crate) fn stop_tokens(
    config: &str,
    generation_config: Option<&str>,
    eos_token: Option<u32>,
) -> Result<Vec<u32>, InferenceError> {
    let mut tokens: BTreeSet<u32> = end_tokens(config, CONFIG)?.collect();
    if let Some(generation_config) = generation_config {
        tokens.extend(end_tokens(generation_config, GENERATION_CONFIG)?);
    }
    tokens.extend(eos_token);
    Ok(tokens.into_iter().collect())
}

/// The end tokens that the JSON file `name`, of text `json`, names.
fn end_tokens(json: &str, name: &str) -> Result<impl Iterator<Item = u32>, InferenceError> {
    let file: EndTokens = serde_json::from_str(json)
        .map_err(|error| failure(&format!("{name} cannot be read"), error))?;
    let of_the_text = file.text_config.and_then(|text| text.eos_token_id);
    Ok([file.eos_token_id, of_the_text]
        .into_iter()
        .flatten()
        .flat_map(OneOrMore::into_vec))
}

/// The part of a model's JSON settings that names its end tokens.
#[derive(Deserialize)]
struct EndTokens {
    #[serde(default)]
    eos_token_id: Option<OneOrMore>,
    /// The settings of the part that writes text, in a model that also reads
    /// images.
    #[serde(default)]
    text_config: Option<Box<EndTokens>>,
}

/// One token id, or a list of them: the files write either.
#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMore {
    One(u32),
    More(Vec<u32>),
}

impl OneOrMore {
    fn into_vec(self) -> Vec<u32> {
        match self {
            Self::One(token) => vec![token],
            Self::More(tokens) => tokens,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_token_of_the_config_ends_a_reply() {
        assert_eq!(
            stop_tokens(r#"{"eos_token_id": 2}"#, None, None),
            Ok(vec![2])
        );
    }

    #[test]
    fn a_model_that_also_reads_images_names_it_with_its_text_settings() {
        let config = r#"{"text_config": {"eos_token_id": [248044]}, "vision_config": {}}"#;

        assert_eq!(stop_tokens(config, None, Some(7)), Ok(vec![7, 248_044]));
        // A null is as good as nothing.
        let config = r#"{"eos_token_id": null, "text_config": null}"#;
        assert_eq!(stop_tokens(config, None, Some(7)), Ok(vec![7]));
    }

    #[test]
    fn every_end_token_of_the_generation_config_ends_a_reply() {
        let generation_config = r#"{"eos_token_id": [151645, 151643], "top_p": 0.8}"#;

        assert_eq!(
            stop_tokens(r#"{"eos_token_id": 151645}"#, Some(generation_config), None),
            Ok(vec![151643, 151645])
        );
    }

    #[test]
    fn the_tokenizer_s_end_token_ends_a_reply_too() {
        assert_eq!(
            stop_tokens(r#"{"eos_token_id": 2}"#, None, Some(7)),
            Ok(vec![2, 7])
        );
    }

    #[test]
    fn a_model_that_names_no_end_token_has_none() {
        assert_eq!(
            stop_tokens(r#"{"eos_token_id": null}"#, Some("{}"), None),
            Ok(vec![])
        );
    }

    #[test]
    fn a_generation_config_that_is_not_json_is_an_engine_failure() {
        assert!(matches!(
            stop_tokens("{}", Some("oops"), None),
            Err(InferenceError::EngineFailure(text)) if text.contains("generation_config.json")
        ));
    }
}
