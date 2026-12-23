use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Seek};
use std::path::Path;

use libria_application::ports::InferenceError;

use crate::capabilities::capabilities;
use crate::gguf_header::{GgufHeader, read_header};

/// The four bytes every GGUF file starts with.
const GGUF_SIGNATURE: [u8; 4] = *b"GGUF";

/// Checks that `path` is a readable GGUF file that holds a whole chat model
/// llama.cpp knows.
///
/// Called before the server is started, because the server gives its
/// reasons only in its log, and crashes on some files instead of refusing
/// them. What the header does not tell is left to the server.
pub(crate) fn check_gguf_file(path: &Path) -> Result<(), InferenceError> {
    let file = File::open(path).map_err(|_| InferenceError::ModelNotFound)?;
    let mut file = BufReader::new(file);
    check_signature(&mut file)?;
    if file.rewind().is_err() {
        return Ok(());
    }
    match read_header(&mut file) {
        Ok(header) => check_header(&header),
        // The server says what is wrong with it when it loads the file.
        Err(_) => Ok(()),
    }
}

fn check_signature(file: &mut impl Read) -> Result<(), InferenceError> {
    let mut signature = [0; GGUF_SIGNATURE.len()];
    match file.read_exact(&mut signature) {
        Ok(()) if signature == GGUF_SIGNATURE => Ok(()),
        Ok(()) => Err(InferenceError::UnsupportedFormat),
        // The file ends before the signature does: it is not a GGUF file.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => {
            Err(InferenceError::UnsupportedFormat)
        }
        // Anything else, such as a folder, which opens but cannot be read.
        Err(_) => Err(InferenceError::ModelNotFound),
    }
}

fn check_header(header: &GgufHeader) -> Result<(), InferenceError> {
    // Only the first part of a split model names its architecture.
    let Some(architecture) = header.text("general.architecture") else {
        return Ok(());
    };
    // A multi-token prediction head, for example, published on its own.
    if lacks_layers(header) {
        return Err(InferenceError::IncompleteModel);
    }
    let known = &capabilities().chat_architectures;
    if !known.iter().any(|known| known == architecture) {
        let name = architecture.to_owned();
        return Err(InferenceError::UnsupportedArchitecture(name));
    }
    // Without one, the server would lay the conversation out as ChatML,
    // whatever the model was trained to read.
    if !header.has_text("tokenizer.chat_template") {
        return Err(InferenceError::MissingChatTemplate);
    }
    Ok(())
}

/// Whether the header describes a model of which some layers are missing
/// from the file. Each layer's tensors are named "blk.<number>.…", and the
/// header says how many layers there are, the last ones of them for
/// multi-token prediction, which a model chats without.
///
/// Only answers yes when sure: a file whose header misses these facts, or
/// whose layers are named otherwise, is left to the server.
fn lacks_layers(header: &GgufHeader) -> bool {
    // The other parts of a split model hold the layers this one lacks.
    if header.integer("split.count").is_some_and(|parts| parts > 1) {
        return false;
    }
    let Some(architecture) = header.text("general.architecture") else {
        return false;
    };
    let Some(layers) = header.integer(&format!("{architecture}.block_count")) else {
        return false;
    };
    let prediction_layers = header
        .integer(&format!("{architecture}.nextn_predict_layers"))
        .unwrap_or(0);
    let present = layer_numbers(header);
    if present.is_empty() {
        return false;
    }
    (0..layers.saturating_sub(prediction_layers)).any(|layer| !present.contains(&layer))
}

/// The numbers of the layers that have tensors in the file.
fn layer_numbers(header: &GgufHeader) -> HashSet<u64> {
    header
        .tensor_names()
        .filter_map(|name| name.strip_prefix("blk.")?.split('.').next()?.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::{GgufBytes, TempFile};

    const TEMPLATE: &str = "{% for message in messages %}{{ message.content }}{% endfor %}";

    /// The header of a model of `layers` layers, the last `mtp_layers` of
    /// them for multi-token prediction, holding the tensors of the layers
    /// `present` only, with a chat template.
    fn model(layers: u32, mtp_layers: u32, present: impl IntoIterator<Item = u32>) -> GgufBytes {
        let mut model = GgufBytes::default()
            .text("general.architecture", "qwen4exp")
            .u32("qwen4exp.block_count", layers)
            .u32("qwen4exp.nextn_predict_layers", mtp_layers)
            .text("tokenizer.chat_template", TEMPLATE)
            .tensor("token_embd.weight");
        for layer in present {
            model = model
                .tensor(&format!("blk.{layer}.attn_q.weight"))
                .tensor(&format!("blk.{layer}.ffn_up.weight"));
        }
        model.tensor("output.weight")
    }

    fn check(name: &str, header: &GgufBytes) -> Result<(), InferenceError> {
        let file = TempFile::with_bytes(name, &header.build());
        check_gguf_file(file.path())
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
        let file = TempFile::with_bytes("not-gguf.bin", b"PK\x03\x04 a zip archive");

        assert_eq!(
            check_gguf_file(file.path()),
            Err(InferenceError::UnsupportedFormat)
        );
    }

    #[test]
    fn a_file_shorter_than_the_gguf_signature_is_unsupported() {
        let file = TempFile::with_bytes("too-short.gguf", b"GG");

        assert_eq!(
            check_gguf_file(file.path()),
            Err(InferenceError::UnsupportedFormat)
        );
    }

    #[test]
    fn a_file_that_starts_like_gguf_passes() {
        let file = TempFile::with_bytes("looks-like.gguf", b"GGUF\x03\x00\x00\x00");

        // Its header ends at once: the server says what is wrong with it.
        assert_eq!(check_gguf_file(file.path()), Ok(()));
    }

    #[test]
    fn a_file_holding_every_layer_of_its_model_passes() {
        assert_eq!(check("whole.gguf", &model(4, 1, 0..4)), Ok(()));
    }

    #[test]
    fn a_file_without_its_multi_token_prediction_layers_passes() {
        // llama.cpp skips these layers unless asked: a model chats without
        // them.
        assert_eq!(check("without-mtp.gguf", &model(4, 1, 0..3)), Ok(()));
    }

    #[test]
    fn a_file_holding_only_the_multi_token_prediction_layer_is_incomplete() {
        assert_eq!(
            check("mtp-only.gguf", &model(4, 1, [3])),
            Err(InferenceError::IncompleteModel)
        );
    }

    #[test]
    fn a_file_missing_one_layer_is_incomplete() {
        assert_eq!(
            check("missing-layer.gguf", &model(4, 0, [0, 1, 3])),
            Err(InferenceError::IncompleteModel)
        );
    }

    #[test]
    fn a_part_of_a_split_model_is_not_judged_alone() {
        // The other parts hold the layers this one lacks.
        let part = model(4, 0, [0]).u32("split.count", 3);

        assert_eq!(check("split-part.gguf", &part), Ok(()));
    }

    #[test]
    fn a_model_naming_its_layers_otherwise_is_not_judged() {
        // llama.cpp checks such a file itself when it loads it.
        let model = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .u32("qwen2.block_count", 2)
            .text("tokenizer.chat_template", TEMPLATE)
            .tensor("dec.blk.0.attn_q.weight");

        assert_eq!(check("other-names.gguf", &model), Ok(()));
    }

    #[test]
    fn a_model_that_does_not_chat_is_refused_by_its_architecture() {
        // gpt-oss's eagle3 draft head crashes the server; llama.cpp knows
        // "clip" but not "strata-ple".
        for name in ["eagle3", "clip", "strata-ple"] {
            let model = GgufBytes::default()
                .text("general.architecture", name)
                .tensor("token_embd.weight");

            assert_eq!(
                check(&format!("{name}.gguf"), &model),
                Err(InferenceError::UnsupportedArchitecture(name.to_owned()))
            );
        }
    }

    #[test]
    fn a_model_without_a_chat_template_is_refused() {
        // The server would lay the conversation out as ChatML, which the
        // model may never have seen.
        let model = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .tensor("token_embd.weight");

        assert_eq!(
            check("no-template.gguf", &model),
            Err(InferenceError::MissingChatTemplate)
        );
    }

    #[test]
    fn a_later_part_of_a_split_model_says_nothing_of_the_model() {
        // Only the first part holds the model's metadata: the server says
        // what is wrong when it is given another one.
        let part = GgufBytes::default()
            .u32("split.no", 1)
            .u32("split.count", 3)
            .tensor("blk.2.attn_q.weight");

        assert_eq!(check("later-part.gguf", &part), Ok(()));
    }
}
