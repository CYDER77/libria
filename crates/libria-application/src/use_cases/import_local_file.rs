use std::path::Path;

use libria_domain::LocalModel;

use crate::ApplicationError;
use crate::ports::ModelLibrary;

/// Use case: the user adds a model file they already have to the library.
/// The file stays where it is, and stays theirs: the library never
/// deletes it. A file already in the library is not added twice. Returns
/// a library `FileNotFound` error when there is no file at `path`.
pub fn import_local_file(
    library: &mut dyn ModelLibrary,
    path: &Path,
) -> Result<LocalModel, ApplicationError> {
    Ok(library.import(path)?)
}

#[cfg(test)]
mod tests {
    use libria_domain::ModelOrigin;

    use super::*;
    use crate::fakes::FakeModelLibrary;
    use crate::ports::LibraryError;

    fn path() -> &'static Path {
        Path::new("/home/me/llama.gguf")
    }

    #[test]
    fn an_imported_file_enters_the_library_where_it_is_with_its_size() {
        let mut library = FakeModelLibrary::default().with_user_file(path(), 8_000);

        let model = import_local_file(&mut library, path()).unwrap();

        assert_eq!(model.path(), path());
        assert_eq!(model.size_bytes(), 8_000);
        assert_eq!(model.origin(), &ModelOrigin::Imported);
        assert_eq!(library.list(), Ok(vec![model]));
    }

    #[test]
    fn a_file_imported_twice_is_in_the_library_once() {
        let mut library = FakeModelLibrary::default().with_user_file(path(), 8_000);

        let first = import_local_file(&mut library, path()).unwrap();
        let second = import_local_file(&mut library, path()).unwrap();

        assert_eq!(first, second);
        assert_eq!(library.list(), Ok(vec![first]));
    }

    #[test]
    fn importing_a_file_that_does_not_exist_is_not_found_and_adds_nothing() {
        let mut library = FakeModelLibrary::default();

        assert_eq!(
            import_local_file(&mut library, path()),
            Err(ApplicationError::Library(LibraryError::FileNotFound))
        );
        assert_eq!(library.list(), Ok(vec![]));
    }
}
