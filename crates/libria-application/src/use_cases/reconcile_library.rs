use libria_domain::LocalModel;

use crate::ApplicationError;
use crate::ports::ModelLibrary;

/// Use case, run as the app starts: brings the library up to date with
/// the disk. A model whose file is gone (deleted, moved, or on a drive not
/// plugged in) is marked missing but kept, so that it comes back with its
/// file; one whose file is back is no longer missing. Gives the models
/// missing now.
pub fn reconcile_library(
    library: &mut dyn ModelLibrary,
) -> Result<Vec<LocalModel>, ApplicationError> {
    library.reconcile()?;
    let mut models = library.list()?;
    models.retain(LocalModel::is_missing);
    Ok(models)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use libria_domain::{ModelFormat, Timestamp};

    use super::*;
    use crate::contract::model_library::LibraryDisk;
    use crate::fakes::{FakeModelLibrary, gguf_abilities};

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    /// A library that imported two files of its disk.
    fn library_of_two() -> FakeModelLibrary {
        let mut library = FakeModelLibrary::default()
            .with_gguf_file("/home/me/kept.gguf", 64)
            .with_gguf_file("/home/me/deleted.gguf", 64);
        library
            .import(Path::new("/home/me/kept.gguf"), at(1), &gguf_abilities())
            .unwrap();
        library
            .import(Path::new("/home/me/deleted.gguf"), at(2), &gguf_abilities())
            .unwrap();
        library
    }

    #[test]
    fn a_model_whose_file_was_deleted_is_marked_missing_kept_and_given() {
        let mut library = library_of_two();
        library.delete_file(Path::new("/home/me/deleted.gguf"));

        let missing = reconcile_library(&mut library).unwrap();

        let mut deleted =
            LocalModel::imported("/home/me/deleted.gguf", 64, ModelFormat::Gguf, at(2)).unwrap();
        deleted.set_missing(true);
        assert_eq!(missing, [deleted.clone()]);
        let kept =
            LocalModel::imported("/home/me/kept.gguf", 64, ModelFormat::Gguf, at(1)).unwrap();
        assert_eq!(library.list(), Ok(vec![kept, deleted]));
    }

    #[test]
    fn a_library_whose_files_are_all_there_has_none_missing() {
        let mut library = library_of_two();

        assert_eq!(reconcile_library(&mut library), Ok(vec![]));
    }
}
