use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Seek};
use std::path::Path;

use libria_application::ports::InferenceError;

use crate::gguf_header::{GgufHeader, read_header};

/// The four bytes every GGUF file starts with.
const GGUF_SIGNATURE: [u8; 4] = *b"GGUF";

/// Checks that `path` is a readable file that starts like a GGUF file and
/// holds a whole model.
///
/// Called before llama.cpp loads the file, because llama.cpp only reports
/// that loading failed, never why, and because it accepts some files that
/// lack layers, then crashes the whole app at the first reply. Returns
/// [`InferenceError::ModelNotFound`] when the file is missing or cannot be
/// read, [`InferenceError::UnsupportedFormat`] when it is not a GGUF file,
/// and [`InferenceError::IncompleteModel`] when it lacks some of its
/// model's layers.
pub(crate) fn check_gguf_file(path: &Path) -> Result<(), InferenceError> {
    let file = File::open(path).map_err(|_| InferenceError::ModelNotFound)?;
    let mut file = BufReader::new(file);
    check_signature(&mut file)?;
    check_whole_model(&mut file)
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

/// Refuses a GGUF file that lacks some of its model's layers, such as a
/// multi-token prediction head published on its own. A header that cannot
/// be read is left to llama.cpp, which reports it when it loads the file.
fn check_whole_model(file: &mut BufReader<File>) -> Result<(), InferenceError> {
    if file.rewind().is_err() {
        return Ok(());
    }
    match read_header(file) {
        Ok(header) if lacks_layers(&header) => Err(InferenceError::IncompleteModel),
        _ => Ok(()),
    }
}

/// Whether the header describes a model of which some layers are missing
/// from the file. Each layer's tensors are named "blk.<number>.…", and the
/// header says how many layers there are, the last ones of them for
/// multi-token prediction, which a model chats without.
///
/// Only answers yes when sure: a file whose header misses these facts, or
/// whose layers are named otherwise, is left to llama.cpp.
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

    /// The header of a model of `layers` layers, the last `mtp_layers` of
    /// them for multi-token prediction, holding the tensors of the layers
    /// `present` only.
    fn model(layers: u32, mtp_layers: u32, present: impl IntoIterator<Item = u32>) -> GgufBytes {
        let mut model = GgufBytes::default()
            .text("general.architecture", "qwen4exp")
            .u32("qwen4exp.block_count", layers)
            .u32("qwen4exp.nextn_predict_layers", mtp_layers)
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

        // Its header ends at once: llama.cpp says what is wrong with it.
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
        // T5 names its layers "enc.blk.0…" and "dec.blk.0…": llama.cpp
        // checks such a file itself when it loads it.
        let model = GgufBytes::default()
            .text("general.architecture", "t5")
            .u32("t5.block_count", 2)
            .tensor("enc.blk.0.attn_q.weight")
            .tensor("dec.blk.0.attn_q.weight");

        assert_eq!(check("t5.gguf", &model), Ok(()));
    }
}
