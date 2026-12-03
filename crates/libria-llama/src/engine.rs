use std::ops::ControlFlow;

use libria_application::ports::{InferenceEngine, InferenceError};
use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat};
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatTemplate, LlamaModel};
use llama_cpp_2::token::LlamaToken;

use crate::LlamaSettings;
use crate::backend::backend;
use crate::errors::IntoPortError;
use crate::{chat, generation, limits, model_file};

/// Runs GGUF models with llama.cpp: the adapter behind the application's
/// [`InferenceEngine`] port.
///
/// Each reply re-reads the whole conversation in a fresh context, which is
/// simple and always correct; reusing the previous reply's work is a later
/// optimisation.
#[derive(Debug)]
pub struct LlamaEngine {
    settings: LlamaSettings,
    loaded: Option<LoadedModel>,
}

impl LlamaEngine {
    /// An engine with no model loaded yet, which will run the models it
    /// loads with `settings`.
    pub fn new(settings: LlamaSettings) -> Self {
        Self {
            settings,
            loaded: None,
        }
    }
}

impl InferenceEngine for LlamaEngine {
    /// Loads the model and its chat template. The file is checked first, so
    /// a wrong path keeps the current model loaded. Then the current model
    /// is unloaded before the new one loads, so the two never take memory
    /// at the same time: if loading fails, no model is loaded afterwards.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        match model.format() {
            ModelFormat::Gguf => model_file::check_gguf_file(model.path())?,
        }
        self.loaded = None;
        self.loaded = Some(LoadedModel::load(model, self.settings)?);
        Ok(())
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
        let loaded = self.loaded.as_ref().ok_or(InferenceError::NoModelLoaded)?;
        let prompt = loaded.prompt_tokens(messages)?;
        let context_size =
            limits::context_size(self.settings.context_size, loaded.model.n_ctx_train());
        generation::write_reply(
            &loaded.model,
            &prompt,
            context_size,
            self.settings.threads,
            params,
            on_chunk,
        )
    }
}

/// A model in memory, with the chat template read from its file and the
/// description it was loaded from.
#[derive(Debug)]
struct LoadedModel {
    descriptor: ModelDescriptor,
    model: LlamaModel,
    template: LlamaChatTemplate,
}

impl LoadedModel {
    fn load(descriptor: &ModelDescriptor, settings: LlamaSettings) -> Result<Self, InferenceError> {
        let params = LlamaModelParams::default().with_n_gpu_layers(settings.gpu_layers);
        let model = LlamaModel::load_from_file(backend()?, descriptor.path(), &params)
            .map_err(IntoPortError::into_port_error)?;
        let template = chat::chat_template(&model)?;
        Ok(Self {
            descriptor: descriptor.clone(),
            model,
            template,
        })
    }

    /// The tokens of the prompt the model reads for `messages`.
    fn prompt_tokens(&self, messages: &[Message]) -> Result<Vec<LlamaToken>, InferenceError> {
        let prompt = chat::format_prompt(&self.model, &self.template, messages)?;
        // The template writes markers such as `<|im_start|>`, which must be
        // read as the special tokens they stand for, not as plain text. The
        // model's start-of-text token is added when its vocabulary asks.
        Ok(self.model.vocab().tokenize(prompt.as_bytes(), true, true))
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::Role;

    use super::*;
    use crate::test_files::{GgufBytes, TempFile};

    fn engine() -> LlamaEngine {
        LlamaEngine::new(LlamaSettings::default())
    }

    fn gguf_at(path: &std::path::Path) -> ModelDescriptor {
        ModelDescriptor::new("Test model", path, ModelFormat::Gguf).unwrap()
    }

    #[test]
    fn a_reply_asked_for_before_any_model_is_loaded_is_refused() {
        let messages = [Message::new(Role::User, "Hello").unwrap()];

        let result = engine().generate(&messages, GenerationParams::default(), &mut |_| {
            ControlFlow::Continue(())
        });

        assert_eq!(result, Err(InferenceError::NoModelLoaded));
    }

    #[test]
    fn loading_a_missing_file_reports_it_as_not_found() {
        let model = gguf_at(std::path::Path::new("/no/such/model.gguf"));

        assert_eq!(
            engine().load_model(&model),
            Err(InferenceError::ModelNotFound)
        );
    }

    #[test]
    fn loading_a_file_that_is_not_gguf_reports_an_unsupported_format() {
        let file = TempFile::with_bytes("engine-not-gguf.bin", b"just some text");

        assert_eq!(
            engine().load_model(&gguf_at(file.path())),
            Err(InferenceError::UnsupportedFormat)
        );
    }

    #[test]
    fn loading_a_damaged_gguf_file_reports_an_engine_failure() {
        // A GGUF signature followed by a version that does not exist.
        let file = TempFile::with_bytes("engine-damaged.gguf", b"GGUF\0\0\0\0");

        assert!(matches!(
            engine().load_model(&gguf_at(file.path())),
            Err(InferenceError::EngineFailure(_))
        ));
    }

    #[test]
    fn loading_only_part_of_a_model_is_refused_before_llama_cpp_reads_it() {
        // A multi-token prediction head: its last layer, without the others.
        let header = GgufBytes::default()
            .text("general.architecture", "qwen4exp")
            .u32("qwen4exp.block_count", 3)
            .u32("qwen4exp.nextn_predict_layers", 1)
            .tensor("token_embd.weight")
            .tensor("blk.2.nextn.eh_proj.weight")
            .tensor("output.weight")
            .build();
        let file = TempFile::with_bytes("engine-mtp-only.gguf", &header);

        assert_eq!(
            engine().load_model(&gguf_at(file.path())),
            Err(InferenceError::IncompleteModel)
        );
    }

    #[test]
    fn no_model_is_reported_before_any_load() {
        assert_eq!(engine().loaded_model(), None);
    }

    #[test]
    fn no_model_is_reported_after_a_failed_load() {
        let file = TempFile::with_bytes("engine-damaged-twice.gguf", b"GGUF\0\0\0\0");
        let mut engine = engine();

        let _ = engine.load_model(&gguf_at(file.path()));

        assert_eq!(engine.loaded_model(), None);
    }

    #[test]
    fn the_engine_can_be_moved_to_another_thread() {
        // The desktop app moves the engine to the engine thread that owns
        // it, which needs the engine to be `Send`. This only compiles if it
        // is.
        fn assert_send<T: Send>() {}
        assert_send::<LlamaEngine>();
    }
}
