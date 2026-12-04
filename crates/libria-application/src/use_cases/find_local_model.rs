use std::path::Path;

use libria_domain::LocalModel;

use crate::ApplicationError;
use crate::ports::{LibraryError, ModelLibrary};

/// Use case: the model of the library whose file is at `path`, for example
/// the one the user picked to load. Returns a library `NotInLibrary` error
/// when no model has this path.
pub fn find_local_model(
    library: &dyn ModelLibrary,
    path: &Path,
) -> Result<LocalModel, ApplicationError> {
    library
        .list()?
        .into_iter()
        .find(|model| model.path() == path)
        .ok_or(ApplicationError::Library(LibraryError::NotInLibrary))
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelFormat, Timestamp};

    use super::*;
    use crate::fakes::FakeModelLibrary;

    fn model(path: &str) -> LocalModel {
        LocalModel::imported(path, 64, ModelFormat::Gguf, Timestamp::from_unix_millis(0)).unwrap()
    }

    fn library() -> FakeModelLibrary {
        let mut library = FakeModelLibrary::default();
        library.add(&model("/home/me/first.gguf")).unwrap();
        library.add(&model("/home/me/second.gguf")).unwrap();
        library
    }

    #[test]
    fn the_model_at_a_path_of_the_library_is_found() {
        assert_eq!(
            find_local_model(&library(), Path::new("/home/me/second.gguf")),
            Ok(model("/home/me/second.gguf"))
        );
    }

    #[test]
    fn a_path_that_is_not_in_the_library_is_not_found() {
        assert_eq!(
            find_local_model(&library(), Path::new("/home/me/other.gguf")),
            Err(ApplicationError::Library(LibraryError::NotInLibrary))
        );
    }
}
