use libria_domain::LocalModel;

use crate::ApplicationError;
use crate::ports::InferenceEngine;

/// Use case: the user picks a model of the library, which the engine loads
/// so that the next replies use it. The model is named after its file.
///
/// A refused load leaves no model loaded, not even the one before, which
/// an engine may keep when it refuses a model before reading it: the
/// window then says that no model is loaded, and that model must not go
/// on taking memory, nor stay in use where no one can choose it.
pub fn load_model(
    engine: &mut dyn InferenceEngine,
    model: &LocalModel,
) -> Result<(), ApplicationError> {
    let loaded = load(engine, model);
    if loaded.is_err() {
        engine.unload_model();
    }
    loaded
}

fn load(engine: &mut dyn InferenceEngine, model: &LocalModel) -> Result<(), ApplicationError> {
    engine.load_model(&model.descriptor()?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{DomainError, ModelDescriptor, ModelFormat, Timestamp};

    use super::*;
    use crate::fakes::FakeEngine;
    use crate::ports::InferenceError;

    fn some_model() -> LocalModel {
        LocalModel::imported(
            "/models/tiny.gguf",
            64,
            ModelFormat::Gguf,
            Timestamp::from_unix_millis(0),
        )
        .unwrap()
    }

    #[test]
    fn loading_a_model_of_the_library_hands_the_engine_its_gguf_file_named_after_it() {
        let mut engine = FakeEngine::default();

        assert_eq!(load_model(&mut engine, &some_model()), Ok(()));
        assert_eq!(
            engine.load_calls(),
            [ModelDescriptor::new("tiny.gguf", "/models/tiny.gguf", ModelFormat::Gguf).unwrap()]
        );
    }

    #[test]
    fn a_model_whose_path_names_no_file_is_refused_before_the_engine() {
        let mut engine = FakeEngine::default();
        let nameless =
            LocalModel::imported("/", 64, ModelFormat::Gguf, Timestamp::from_unix_millis(0))
                .unwrap();

        assert_eq!(
            load_model(&mut engine, &nameless),
            Err(ApplicationError::Domain(DomainError::EmptyModelName))
        );
        assert_eq!(engine.load_calls(), []);
    }

    fn broken_model() -> LocalModel {
        LocalModel::imported(
            "/models/broken.gguf",
            64,
            ModelFormat::Gguf,
            Timestamp::from_unix_millis(0),
        )
        .unwrap()
    }

    #[test]
    fn a_refused_model_leaves_no_model_loaded_not_even_the_one_before() {
        // The engine keeps the model it had, as a check before loading
        // lets it.
        let mut engine = FakeEngine::default()
            .refusing_to_load(broken_model().path(), InferenceError::IncompleteModel);
        load_model(&mut engine, &some_model()).unwrap();

        let loaded = load_model(&mut engine, &broken_model());

        assert_eq!(
            loaded,
            Err(ApplicationError::Inference(InferenceError::IncompleteModel))
        );
        assert_eq!(engine.loaded_model(), None);
    }

    #[test]
    fn a_model_refused_before_the_engine_leaves_no_model_loaded_either() {
        let mut engine = FakeEngine::default();
        load_model(&mut engine, &some_model()).unwrap();
        let nameless =
            LocalModel::imported("/", 64, ModelFormat::Gguf, Timestamp::from_unix_millis(0))
                .unwrap();

        assert!(load_model(&mut engine, &nameless).is_err());
        assert_eq!(engine.loaded_model(), None);
    }

    #[test]
    fn a_load_failure_is_reported_as_an_inference_error() {
        let mut engine = FakeEngine::failing_to_load(InferenceError::UnsupportedFormat);

        assert_eq!(
            load_model(&mut engine, &some_model()),
            Err(ApplicationError::Inference(
                InferenceError::UnsupportedFormat
            ))
        );
    }
}
