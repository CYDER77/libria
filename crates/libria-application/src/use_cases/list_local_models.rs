use libria_domain::LocalModel;

use crate::ApplicationError;
use crate::ports::ModelLibrary;

/// Use case: the user looks at the model files on their computer, those
/// downloaded and those imported, in the order they were added. A model
/// whose file was missing when the library last looked is listed too,
/// marked as such.
pub fn list_local_models(library: &dyn ModelLibrary) -> Result<Vec<LocalModel>, ApplicationError> {
    Ok(library.list()?)
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelFormat, Timestamp};

    use super::*;
    use crate::fakes::FakeModelLibrary;

    fn model(path: &str, added_at: i64) -> LocalModel {
        LocalModel::imported(
            path,
            64,
            ModelFormat::Gguf,
            Timestamp::from_unix_millis(added_at),
        )
        .unwrap()
    }

    #[test]
    fn the_models_are_listed_in_the_order_they_were_added_missing_ones_included() {
        let mut library = FakeModelLibrary::default();
        let mut missing = model("/media/usb/gone.gguf", 2);
        missing.set_missing(true);
        library.add(&model("/home/me/first.gguf", 1)).unwrap();
        library.add(&missing).unwrap();
        library.add(&model("/home/me/last.gguf", 3)).unwrap();

        let listed = list_local_models(&library).unwrap();

        assert_eq!(
            listed,
            [
                model("/home/me/first.gguf", 1),
                missing,
                model("/home/me/last.gguf", 3)
            ]
        );
    }
}
