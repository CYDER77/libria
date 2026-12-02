use std::path::Path;

use libria_domain::LocalModel;

use crate::ApplicationError;
use crate::ports::{Clock, ModelLibrary};

/// Use case: the user adds a model file they already have to the library.
/// The file stays where it is, and stays theirs: the library never
/// deletes it. A file already in the library is not added twice.
///
/// Returns a library `FileNotFound` error when there is no file at `path`
/// or it cannot be read, and `UnsupportedFormat` when it is not a GGUF
/// file: the library checks it before adding it.
pub fn import_local_file(
    library: &mut dyn ModelLibrary,
    clock: &dyn Clock,
    path: &Path,
) -> Result<LocalModel, ApplicationError> {
    Ok(library.import(path, clock.now())?)
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelOrigin, Timestamp};

    use super::*;
    use crate::contract::model_library::LibraryDisk;
    use crate::fakes::{FakeClock, FakeModelLibrary};
    use crate::ports::LibraryError;

    fn path() -> &'static Path {
        Path::new("/home/me/llama.gguf")
    }

    fn clock() -> FakeClock {
        FakeClock::at(Timestamp::from_unix_millis(7_000))
    }

    #[test]
    fn an_imported_file_enters_the_library_where_it_is_with_its_size_and_the_time() {
        let mut library = FakeModelLibrary::default().with_gguf_file(path(), 8_000);

        let model = import_local_file(&mut library, &clock(), path()).unwrap();

        assert_eq!(model.path(), path());
        assert_eq!(model.size_bytes(), 8_000);
        assert_eq!(model.origin(), &ModelOrigin::Imported);
        assert_eq!(model.added_at(), Timestamp::from_unix_millis(7_000));
        assert_eq!(library.list(), Ok(vec![model]));
    }

    #[test]
    fn a_file_imported_twice_is_in_the_library_once() {
        let mut library = FakeModelLibrary::default().with_gguf_file(path(), 8_000);
        let clock = clock();

        let first = import_local_file(&mut library, &clock, path()).unwrap();
        clock.set(Timestamp::from_unix_millis(9_000));
        let second = import_local_file(&mut library, &clock, path()).unwrap();

        assert_eq!(first, second);
        assert_eq!(library.list(), Ok(vec![first]));
    }

    #[test]
    fn importing_a_file_that_does_not_exist_is_not_found_and_adds_nothing() {
        let mut library = FakeModelLibrary::default();

        assert_eq!(
            import_local_file(&mut library, &clock(), path()),
            Err(ApplicationError::Library(LibraryError::FileNotFound))
        );
        assert_eq!(library.list(), Ok(vec![]));
    }

    #[test]
    fn importing_a_file_that_is_not_gguf_is_refused_and_adds_nothing() {
        let mut library =
            FakeModelLibrary::default().with_file(path(), b"PK\x03\x04 a zip archive");

        assert_eq!(
            import_local_file(&mut library, &clock(), path()),
            Err(ApplicationError::Library(LibraryError::UnsupportedFormat))
        );
        assert_eq!(library.list(), Ok(vec![]));
        assert!(library.file_exists(path()));
    }
}
