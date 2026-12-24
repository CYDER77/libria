//! How the cache keeps what a GGUF file's header says: the facts read from
//! it, a few kilobytes, rather than the megabytes they were read in. They
//! are those of the libria-gguf of that day: after a change of what it
//! reads, `--refresh` asks for the headers again.

use libria_domain::{
    CandidateForm, ChatTemplate, ConversationMemory, FileHeader, HeaderFacts, WeightsSize,
};
use serde::{Deserialize, Serialize};

use crate::error::CensusError;

/// A header, as kept.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KeptHeader {
    /// [`FileHeader::Damaged`].
    Damaged,
    /// [`FileHeader::Read`].
    Read(KeptFacts),
}

/// [`HeaderFacts`], as kept.
#[derive(Serialize, Deserialize)]
struct KeptFacts {
    form: KeptForm,
    architecture: Option<String>,
    holds_layers: bool,
    tensor_types: Vec<u32>,
    /// Left out of the caches written before 2026-12-24, as is the memory
    /// of a conversation.
    #[serde(default)]
    layer_weights: KeptWeights,
    least_file_bytes: u64,
    #[serde(default)]
    conversation: KeptConversation,
    chat_template: Option<KeptTemplate>,
}

/// [`WeightsSize`], as kept.
#[derive(Default, Serialize, Deserialize)]
struct KeptWeights {
    count: u64,
    bytes: u64,
}

/// [`ConversationMemory`], as kept.
#[derive(Default, Serialize, Deserialize)]
struct KeptConversation {
    bytes_per_token: Option<u64>,
    trained_context: Option<u32>,
}

/// [`CandidateForm`], as kept.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KeptForm {
    Model,
    Companion,
    Incomplete,
}

/// [`ChatTemplate`], as kept.
#[derive(Serialize, Deserialize)]
struct KeptTemplate {
    source: String,
    bos_token: Option<String>,
    eos_token: Option<String>,
}

/// `header` as JSON, to keep.
pub(crate) fn encode(header: &FileHeader) -> Result<String, CensusError> {
    let kept = match header {
        FileHeader::Damaged => KeptHeader::Damaged,
        FileHeader::Read(facts) => KeptHeader::Read(KeptFacts {
            form: match facts.form {
                CandidateForm::Model => KeptForm::Model,
                CandidateForm::Companion => KeptForm::Companion,
                CandidateForm::Incomplete => KeptForm::Incomplete,
            },
            architecture: facts.architecture.clone(),
            holds_layers: facts.holds_layers,
            tensor_types: facts.tensor_types.clone(),
            layer_weights: KeptWeights {
                count: facts.layer_weights.count,
                bytes: facts.layer_weights.bytes,
            },
            least_file_bytes: facts.least_file_bytes,
            conversation: KeptConversation {
                bytes_per_token: facts.conversation.bytes_per_token,
                trained_context: facts.conversation.trained_context,
            },
            chat_template: facts.chat_template.as_ref().map(|template| KeptTemplate {
                source: template.source().to_owned(),
                bos_token: template.bos_token().map(str::to_owned),
                eos_token: template.eos_token().map(str::to_owned),
            }),
        }),
    };
    serde_json::to_string(&kept).map_err(|error| CensusError::Hub(error.to_string()))
}

/// The header kept as `text`.
pub(crate) fn decode(text: &str) -> Result<FileHeader, CensusError> {
    let kept = serde_json::from_str(text)
        .map_err(|error| CensusError::Hub(format!("a header kept: {error}")))?;
    let facts = match kept {
        KeptHeader::Damaged => return Ok(FileHeader::Damaged),
        KeptHeader::Read(facts) => facts,
    };
    Ok(FileHeader::Read(HeaderFacts {
        form: match facts.form {
            KeptForm::Model => CandidateForm::Model,
            KeptForm::Companion => CandidateForm::Companion,
            KeptForm::Incomplete => CandidateForm::Incomplete,
        },
        architecture: facts.architecture,
        holds_layers: facts.holds_layers,
        tensor_types: facts.tensor_types,
        layer_weights: WeightsSize {
            count: facts.layer_weights.count,
            bytes: facts.layer_weights.bytes,
        },
        least_file_bytes: facts.least_file_bytes,
        conversation: ConversationMemory {
            bytes_per_token: facts.conversation.bytes_per_token,
            trained_context: facts.conversation.trained_context,
        },
        // Not kept: no verdict depends on it.
        recommended_sampling: Vec::new(),
        chat_template: facts.chat_template.map(|template| {
            ChatTemplate::new(template.source)
                .with_special_tokens(template.bos_token.as_deref(), template.eos_token.as_deref())
        }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_kept_comes_back_as_it_was() {
        for form in [
            CandidateForm::Model,
            CandidateForm::Companion,
            CandidateForm::Incomplete,
        ] {
            let header = FileHeader::Read(HeaderFacts {
                form,
                architecture: Some("qwen35".to_owned()),
                holds_layers: true,
                tensor_types: vec![0, 12, 142],
                layer_weights: WeightsSize {
                    count: 27_000_000_000,
                    bytes: 9_600_000_000,
                },
                least_file_bytes: 7_912_178_944,
                conversation: ConversationMemory {
                    bytes_per_token: Some(65_536),
                    trained_context: Some(262_144),
                },
                recommended_sampling: Vec::new(),
                chat_template: Some(
                    ChatTemplate::new("{{ \"messages\" }}\n")
                        .with_special_tokens(None, Some("<|im_end|>")),
                ),
            });

            assert_eq!(decode(&encode(&header).unwrap()).unwrap(), header);
        }
    }

    #[test]
    fn a_header_that_says_little_or_makes_no_sense_comes_back_too() {
        let bare = FileHeader::Read(HeaderFacts {
            form: CandidateForm::Model,
            architecture: None,
            holds_layers: false,
            tensor_types: Vec::new(),
            layer_weights: WeightsSize::default(),
            least_file_bytes: 0,
            conversation: ConversationMemory::default(),
            recommended_sampling: Vec::new(),
            chat_template: None,
        });

        for header in [bare, FileHeader::Damaged] {
            assert_eq!(decode(&encode(&header).unwrap()).unwrap(), header);
        }
    }

    #[test]
    fn a_header_kept_before_a_fact_was_measured_is_read_all_the_same() {
        let kept = r#"{"read": {"form": "model", "architecture": "llama", "holds_layers": true,
            "tensor_types": [1], "least_file_bytes": 7, "bytes_per_token": 65536,
            "chat_template": null}}"#;

        let FileHeader::Read(facts) = decode(kept).unwrap() else {
            panic!("a header read");
        };

        assert_eq!(facts.architecture.as_deref(), Some("llama"));
        // Not measured then: the name of the file stands for its quality.
        assert_eq!(facts.layer_weights, WeightsSize::default());
        // The estimate of that day left out much: better unknown.
        assert_eq!(facts.conversation, ConversationMemory::default());
    }

    #[test]
    fn a_header_kept_by_another_version_is_refused() {
        assert!(decode("{\"read\":{}}").is_err());
    }
}
