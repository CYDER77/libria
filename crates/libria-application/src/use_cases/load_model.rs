use libria_domain::LocalModel;

use crate::ApplicationError;
use crate::ports::InferenceEngine;

/// Use case: the user picks a model of the library, which the engine loads
/// so that the next replies use it. The model is named after its file.
pub fn load_model(
    engine: &mut dyn InferenceEngine,
    model: &LocalModel,
) -> Result<(), ApplicationError> {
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
