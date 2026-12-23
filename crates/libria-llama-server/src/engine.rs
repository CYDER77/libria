use std::ops::ControlFlow;

use libria_application::ports::{InferenceEngine, InferenceError};
use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat};

use crate::server::Server;
use crate::{LlamaServerSettings, ServerProgram, model_file};

/// Runs GGUF models with llama-server, llama.cpp's own HTTP server, in a
/// process apart: the adapter behind the application's [`InferenceEngine`]
/// port. A model that crashes llama.cpp ends that process, not the app.
///
/// One server runs per model loaded; it ends when the model is unloaded or
/// replaced, when the engine is dropped, and with the app, however the app
/// ends. On Linux it also ends with the thread that loaded the model, so a
/// model must be loaded on a thread that lasts as long as it is used.
#[derive(Debug)]
pub struct LlamaServerEngine {
    program: ServerProgram,
    settings: LlamaServerSettings,
    loaded: Option<LoadedModel>,
}

/// A model with the server that runs it.
#[derive(Debug)]
struct LoadedModel {
    descriptor: ModelDescriptor,
    server: Server,
}

impl LlamaServerEngine {
    /// An engine with no model loaded yet, which will run `program` for
    /// each model it loads.
    pub fn new(program: ServerProgram, settings: LlamaServerSettings) -> Self {
        Self {
            program,
            settings,
            loaded: None,
        }
    }
}

impl InferenceEngine for LlamaServerEngine {
    /// Starts a server with the model. The model's file and the server's
    /// own files are checked first, so that a wrong path, or a model in
    /// another format, keeps the current model loaded. Then the current
    /// server is stopped before the new one starts, so the two never take
    /// memory at the same time: if loading fails, no model is loaded.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        match model.format() {
            ModelFormat::Gguf => model_file::check_gguf_file(model.path())?,
            ModelFormat::Safetensors => return Err(InferenceError::UnsupportedFormat),
        }
        self.program
            .verify()
            .map_err(|error| InferenceError::EngineFailure(error.to_string()))?;
        self.loaded = None;
        self.loaded = Some(LoadedModel {
            server: Server::start(&self.program, model.path(), self.settings)?,
            descriptor: model.clone(),
        });
        Ok(())
    }

    /// Stops the server, which frees the model with it.
    fn unload_model(&mut self) {
        self.loaded = None;
    }

    fn loaded_model(&self) -> Option<&ModelDescriptor> {
        self.loaded.as_ref().map(|loaded| &loaded.descriptor)
    }

    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> Result<(), InferenceError> {
        let loaded = self.loaded.as_mut().ok_or(InferenceError::NoModelLoaded)?;
        let outcome = loaded.server.write_reply(messages, params, on_chunk);
        if matches!(
            outcome,
            Err(InferenceError::EngineCrashed(_) | InferenceError::EngineTimedOut(_))
        ) {
            // The server is gone, or hangs: letting go of it stops it.
            self.loaded = None;
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_can_be_moved_to_another_thread() {
        // The desktop app moves the engine to the thread that owns it. This
        // only compiles if it can.
        fn assert_send<T: Send>() {}
        assert_send::<LlamaServerEngine>();
    }
}
