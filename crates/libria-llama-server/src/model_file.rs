use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use libria_application::ports::InferenceError;
use libria_domain::{HeaderFacts, Reason};
use libria_gguf::{GgufError, HeaderReading, read_header};

use crate::capabilities::abilities;

/// Checks that `path` is a readable GGUF file that holds a whole chat model
/// llama.cpp knows.
///
/// Called before the server is started, because the server gives its
/// reasons only in its log, and crashes on some files instead of refusing
/// them. What the header does not tell is left to the server.
pub(crate) fn check_gguf_file(path: &Path) -> Result<(), InferenceError> {
    let mut file = File::open(path).map_err(|_| InferenceError::ModelNotFound)?;
    // A folder opens on Linux, but cannot be read.
    match header(&mut file).map_err(|_| InferenceError::ModelNotFound)? {
        Header::Read(facts) => check_header(&facts),
        Header::NotGguf => Err(InferenceError::UnsupportedFormat),
        // The server says what is wrong with it when it loads the file.
        Header::Damaged => Ok(()),
    }
}

/// Refuses what the header proves that llama.cpp cannot chat with.
fn check_header(facts: &HeaderFacts) -> Result<(), InferenceError> {
    let Some(reason) = facts.refusal(&abilities()) else {
        return Ok(());
    };
    Err(match reason {
        Reason::CompanionFile => InferenceError::CompanionFile,
        Reason::SplitModel | Reason::MissingFiles => InferenceError::IncompleteModel,
        Reason::NotChatModel(name) => InferenceError::NotChatModel(name),
        Reason::UnknownArchitecture(name) => InferenceError::UnsupportedArchitecture(name),
        Reason::NoChatTemplate => InferenceError::MissingChatTemplate,
        Reason::UnsupportedChatTemplate => InferenceError::UnsupportedChatTemplate,
        // A header proves none of these: named so that a new reason is
        // given its error on purpose.
        Reason::UnsupportedQuantization(_)
        | Reason::UnknownTensorType(_)
        | Reason::Gated
        | Reason::TooLarge => InferenceError::EngineFailure(format!("{reason:?}")),
    })
}

/// What was found at the start of a file.
enum Header {
    Read(HeaderFacts),
    NotGguf,
    Damaged,
}

/// How many bytes tell a GGUF file from another.
const SIGNATURE_LENGTH: usize = 4;

/// How much of a file is read first to find its header, in bytes: all of a
/// small model's.
const FIRST_PIECE: u64 = 1024 * 1024;

/// Reads the header of `file` from its start a piece at a time: how long a
/// header is, only reading it tells.
fn header(file: &mut File) -> io::Result<Header> {
    let mut start = Vec::new();
    let mut wanted = FIRST_PIECE;
    loop {
        let read = file.take(wanted).read_to_end(&mut start)?;
        match read_header(&start) {
            Ok(HeaderReading::Facts(facts)) => return Ok(Header::Read(facts)),
            // As much again as there is, to get there in a few steps.
            Ok(HeaderReading::MoreNeeded(more)) if read > 0 => {
                wanted = more.max(start.len() as u64);
            }
            Err(GgufError::NotGguf) => return Ok(Header::NotGguf),
            Ok(HeaderReading::MoreNeeded(_)) if start.len() < SIGNATURE_LENGTH => {
                return Ok(Header::NotGguf);
            }
            // The file ended before its header did.
            Ok(HeaderReading::MoreNeeded(_)) | Err(_) => return Ok(Header::Damaged),
        }
    }
}

#[cfg(test)]
mod tests {
    use libria_gguf::test_support::GgufBytes;
    use tempfile::NamedTempFile;

    use super::*;

    /// The start of a header that names `architecture`.
    fn model(architecture: &str) -> GgufBytes {
        GgufBytes::default()
            .text("general.architecture", architecture)
            .tensor("token_embd.weight")
            .tensor("blk.0.attn_q.weight")
    }

    /// The same, with a chat template.
    fn chat_model(architecture: &str) -> GgufBytes {
        model(architecture).text("tokenizer.chat_template", "{{ messages }}")
    }

    fn check_bytes(bytes: &[u8]) -> Result<(), InferenceError> {
        let file = NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        check_gguf_file(file.path())
    }

    fn check(header: &GgufBytes) -> Result<(), InferenceError> {
        check_bytes(&header.build())
    }

    #[test]
    fn a_missing_file_is_not_found() {
        assert_eq!(
            check_gguf_file(Path::new("/no/such/model.gguf")),
            Err(InferenceError::ModelNotFound)
        );
    }

    #[test]
    fn a_folder_is_not_a_readable_model_file() {
        assert_eq!(
            check_gguf_file(&std::env::temp_dir()),
            Err(InferenceError::ModelNotFound)
        );
    }

    #[test]
    fn a_file_that_does_not_start_like_gguf_is_unsupported() {
        for start in [&b"PK\x03\x04 a zip archive"[..], b"GG", b""] {
            assert_eq!(
                check_bytes(start),
                Err(InferenceError::UnsupportedFormat),
                "{start:?}"
            );
        }
    }

    #[test]
    fn a_damaged_header_is_left_to_the_server_which_says_what_is_wrong() {
        for start in [&b"GGUF\x03\x00\x00\x00"[..], b"GGUF\0\0\0\0"] {
            assert_eq!(check_bytes(start), Ok(()), "{start:?}");
        }
    }

    #[test]
    fn a_chat_model_llama_cpp_knows_passes() {
        assert_eq!(check(&chat_model("qwen2")), Ok(()));
    }

    #[test]
    fn a_header_that_takes_megabytes_is_read_to_its_end() {
        // The vocabulary of a real model; what follows it must be seen.
        let word = "a".repeat(100);
        let words = vec![word.as_str(); 50_000];
        let head = GgufBytes::default()
            .texts("tokenizer.ggml.tokens", &words)
            .text("general.architecture", "qwen2")
            .u32("qwen2.block_count", 2)
            .tensor("blk.1.attn_q.weight");

        assert_eq!(check(&head), Err(InferenceError::IncompleteModel));
    }

    #[test]
    fn the_first_part_of_a_split_model_passes_and_a_later_one_does_not() {
        // llama.cpp finds the other parts beside the first.
        let first = chat_model("qwen2").u32("split.count", 3);
        let later = GgufBytes::default()
            .u32("split.no", 1)
            .u32("split.count", 3)
            .tensor("blk.2.attn_q.weight");

        assert_eq!(check(&first), Ok(()));
        assert_eq!(check(&later), Err(InferenceError::IncompleteModel));
    }

    #[test]
    fn a_file_that_goes_with_a_model_is_refused_as_such() {
        let projector = chat_model("qwen35").text("general.type", "mmproj");
        // The per-layer embeddings of a model, published apart.
        let embeddings = GgufBytes::default()
            .text("general.architecture", "qwen4exp")
            .tensor("per_layer_token_embd.weight");

        for companion in [model("clip"), projector, embeddings] {
            assert_eq!(check(&companion), Err(InferenceError::CompanionFile));
        }
    }

    #[test]
    fn a_model_that_does_not_chat_is_told_from_one_llama_cpp_does_not_know() {
        // gpt-oss's eagle3 draft head crashes the server.
        assert_eq!(
            check(&chat_model("eagle3")),
            Err(InferenceError::NotChatModel("eagle3".to_owned()))
        );
        assert_eq!(
            check(&chat_model("strata-ple")),
            Err(InferenceError::UnsupportedArchitecture(
                "strata-ple".to_owned()
            ))
        );
    }

    #[test]
    fn a_model_without_a_chat_template_is_refused() {
        // The server would lay the conversation out as ChatML, which the
        // model may never have seen.
        assert_eq!(
            check(&model("qwen2")),
            Err(InferenceError::MissingChatTemplate)
        );
    }
}
