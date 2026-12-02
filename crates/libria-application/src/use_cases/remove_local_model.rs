use std::path::Path;

use crate::ApplicationError;
use crate::ports::ModelLibrary;

/// Use case: the user takes a model out of the library. A downloaded file
/// is deleted with it, to give its space back; an imported file stays on
/// the user's disk, untouched. Returns a library `NotInLibrary` error
/// when no model of the library has this path.
pub fn remove_local_model(
    library: &mut dyn ModelLibrary,
    path: &Path,
) -> Result<(), ApplicationError> {
    library.remove(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{LocalModel, ModelFile, RemoteFile, RepositoryId, Sha256, Timestamp};

    use super::*;
    use crate::contract::model_library::LibraryDisk;
    use crate::fakes::FakeModelLibrary;
    use crate::ports::LibraryError;

    fn downloaded() -> LocalModel {
        let source = RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            file: ModelFile::new(
                "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                4_000,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
            )
            .unwrap(),
        };
        LocalModel::downloaded(
            "/downloads/qwen.gguf",
            source,
            Some("apache-2.0".to_owned()),
            Timestamp::from_unix_millis(1_000),
        )
        .unwrap()
    }

    fn imported() -> LocalModel {
        LocalModel::imported(
            "/home/me/llama.gguf",
            8_000,
            Timestamp::from_unix_millis(2_000),
        )
        .unwrap()
    }

    /// A library holding both models, with their files on its disk.
    fn library_with_both() -> FakeModelLibrary {
        let mut library = FakeModelLibrary::default()
            .with_gguf_file(downloaded().path(), 4_000)
            .with_gguf_file(imported().path(), 8_000);
        library.add(&downloaded()).unwrap();
        library.add(&imported()).unwrap();
        library
    }

    #[test]
    fn a_removed_model_leaves_the_library_and_the_others_stay() {
        let mut library = library_with_both();

        remove_local_model(&mut library, downloaded().path()).unwrap();

        assert_eq!(library.list(), Ok(vec![imported()]));
    }

    #[test]
    fn removing_a_downloaded_model_deletes_its_file() {
        let mut library = library_with_both();

        remove_local_model(&mut library, downloaded().path()).unwrap();

        assert!(!library.file_exists(downloaded().path()));
    }

    #[test]
    fn removing_an_imported_model_keeps_the_user_s_file() {
        let mut library = library_with_both();

        remove_local_model(&mut library, imported().path()).unwrap();

        assert_eq!(library.list(), Ok(vec![downloaded()]));
        assert!(library.file_exists(imported().path()));
    }

    #[test]
    fn removing_a_path_that_is_not_in_the_library_is_not_found() {
        let mut library = library_with_both();

        assert_eq!(
            remove_local_model(&mut library, Path::new("/elsewhere.gguf")),
            Err(ApplicationError::Library(LibraryError::NotInLibrary))
        );
    }
}
