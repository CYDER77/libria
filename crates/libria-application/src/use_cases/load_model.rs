use libria_domain::ModelDescriptor;

use crate::ApplicationError;
use crate::ports::InferenceEngine;

/// Use case: the user picks a model, which the engine loads so that the
/// next replies use it.
pub fn load_model(
    engine: &mut dyn InferenceEngine,
    model: &ModelDescriptor,
) -> Result<(), ApplicationError> {
    engine.load_model(model)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::ModelFormat;

    use super::*;
    use crate::fakes::FakeEngine;
    use crate::ports::InferenceError;

    fn some_model() -> ModelDescriptor {
        ModelDescriptor::new("Tiny", "/models/tiny.gguf", ModelFormat::Gguf).unwrap()
    }

    #[test]
    fn loading_a_model_hands_it_to_the_engine() {
        let mut engine = FakeEngine::default();

        assert_eq!(load_model(&mut engine, &some_model()), Ok(()));
        assert_eq!(engine.load_calls(), [some_model()]);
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
