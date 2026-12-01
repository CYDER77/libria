use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

use libria_application::ports::InferenceError;

/// The four bytes every GGUF file starts with.
const GGUF_SIGNATURE: [u8; 4] = *b"GGUF";

/// Checks that `path` is a readable file that starts like a GGUF file.
///
/// Called before llama.cpp loads the file, because llama.cpp only reports
/// that loading failed, never why. Returns [`InferenceError::ModelNotFound`]
/// when the file is missing or cannot be read, and
/// [`InferenceError::UnsupportedFormat`] when it is not a GGUF file.
pub(crate) fn check_gguf_file(path: &Path) -> Result<(), InferenceError> {
    let mut file = File::open(path).map_err(|_| InferenceError::ModelNotFound)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::TempFile;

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

        assert_eq!(check_gguf_file(file.path()), Ok(()));
    }
}
