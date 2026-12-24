use std::fmt;
use std::num::NonZeroU32;
use std::path::Path;

use libria_application::ports::{
    InferenceEngine, InferenceError, OnChunk, StopReason, SystemMemory, ThinkingControls,
};
use libria_domain::{
    GenerationParams, MemoryShortage, Message, ModelDescriptor, ModelFormat, ModelSettings, Reason,
};

use crate::model_file::{CheckedFile, check_gguf_file};
use crate::server::Server;
use crate::window::{MachineMemory, Window, margins_mib};
use crate::{LlamaServerSettings, ServerProgram, devices};

/// Runs GGUF models with llama-server, llama.cpp's own HTTP server, in a
/// process apart: the adapter behind the application's [`InferenceEngine`]
/// port. A model that crashes llama.cpp ends that process, not the app.
///
/// One server runs per model loaded; it ends when the model is unloaded or
/// replaced, when the engine is dropped, and with the app, however the app
/// ends. On Linux it also ends with the thread that loaded the model, so a
/// model must be loaded on a thread that lasts as long as it is used.
pub struct LlamaServerEngine {
    program: ServerProgram,
    settings: LlamaServerSettings,
    memory: Box<dyn SystemMemory + Send>,
    loaded: Option<LoadedModel>,
}

/// A model with the server that runs it.
#[derive(Debug)]
struct LoadedModel {
    descriptor: ModelDescriptor,
    /// About how much memory it takes.
    held_bytes: u64,
    server: Server,
}

impl LlamaServerEngine {
    /// An engine with no model loaded yet, which will run `program` for
    /// each model it loads, and ask `memory` how much the computer has to
    /// spare before loading one.
    pub fn new(
        program: ServerProgram,
        settings: LlamaServerSettings,
        memory: Box<dyn SystemMemory + Send>,
    ) -> Self {
        Self {
            program,
            settings,
            memory,
            loaded: None,
        }
    }
}

impl LlamaServerEngine {
    /// The model's file, once nothing is found against it: what its header
    /// says, the server's own files, and the memory it needs, compared with
    /// what will be free once this engine's model and `freed_bytes` more are
    /// given back.
    fn checked(
        &self,
        model: &ModelDescriptor,
        freed_bytes: u64,
    ) -> Result<CheckedFile, InferenceError> {
        let file = match model.format() {
            ModelFormat::Gguf => check_gguf_file(model.path())?,
            ModelFormat::Safetensors => return Err(InferenceError::UnsupportedFormat),
        };
        self.program
            .verify()
            .map_err(|error| InferenceError::EngineFailure(error.to_string()))?;
        match self.shortage(&file, freed_bytes.saturating_add(self.held_bytes())) {
            Some(shortage) => Err(Reason::TooLarge(Some(shortage)).into()),
            None => Ok(file),
        }
    }

    /// By how much the model of `file` clearly fits nowhere with the
    /// shortest window worth loading it for: llama.cpp spreads a model over
    /// the graphics cards and the computer's memory. `None` when it may fit,
    /// or when it is not known how much is free.
    fn shortage(&self, file: &CheckedFile, freed_bytes: u64) -> Option<MemoryShortage> {
        let missing_in = |free: u64| file.facts.memory_shortage(file.bytes, free);
        let free = self.memory.available_bytes()?.saturating_add(freed_bytes);
        missing_in(free)?;
        // Asked last, as it takes the server a third of a second.
        let on_cards = devices::cards(&self.program)?
            .iter()
            // Counted already: it is the computer's.
            .filter(|card| card.shares_memory != Some(true))
            .fold(0, |sum: u64, card| sum.saturating_add(card.free_bytes));
        missing_in(free.saturating_add(on_cards))
    }

    /// The context window to open for the model of `file`, now that the
    /// model before it is gone.
    fn window_for(&self, file: &CheckedFile) -> Window {
        if let Some(tokens) = self.settings.context_size {
            return Window::Exactly(tokens);
        }
        let memory = MachineMemory {
            total_bytes: self.memory.total_bytes(),
            available_bytes: self.memory.available_bytes(),
        };
        let cards = devices::cards(&self.program).unwrap_or_default();
        let set_aside = u64::from(self.settings.prompt_cache_mib) * 1024 * 1024;
        let shortest = file.facts.conversation.shortest_context();
        Window::Fitted {
            shortest: NonZeroU32::new(shortest).unwrap_or(NonZeroU32::MIN),
            margins_mib: margins_mib(&cards, memory, set_aside),
        }
    }

    /// Starts a server with the model at `path`. A window that turns out not
    /// to fit, whatever the server found free, is tried again at its
    /// shortest: some graphics drivers fail on a window they said would fit
    /// (Inkling 2 on an integrated Radeon, ADR 0002).
    fn start_server(&self, path: &Path, file: &CheckedFile) -> Result<Server, InferenceError> {
        let start = |window: &Window| {
            Server::start(&self.program, path, &file.facts, self.settings, window)
        };
        let window = self.window_for(file);
        match (start(&window), window) {
            (Err(error), Window::Fitted { shortest, .. }) if lacked_memory(&error) => {
                tracing::warn!("the context window chosen for the model did not fit: {error}");
                start(&Window::Exactly(shortest))
            }
            (started, _) => started,
        }
    }
}

/// Whether a load may have failed for want of memory: the engine says so, or
/// crashed, as graphics drivers do.
fn lacked_memory(error: &InferenceError) -> bool {
    matches!(
        error,
        InferenceError::EngineCrashed(_)
            | InferenceError::Unusable {
                reason: Reason::TooLarge(_),
                ..
            }
    )
}

/// About how much memory the model of `file` takes, in bytes, with a
/// conversation that fills a window of `context_tokens`.
fn memory_taken_by(file: &CheckedFile, context_tokens: u32) -> u64 {
    let per_token = file.facts.conversation.bytes_per_token.unwrap_or(0);
    file.bytes
        .saturating_add(per_token.saturating_mul(u64::from(context_tokens)))
}

impl fmt::Debug for LlamaServerEngine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LlamaServerEngine")
            .field("program", &self.program)
            .field("settings", &self.settings)
            .field("loaded", &self.loaded)
            .finish_non_exhaustive()
    }
}

impl InferenceEngine for LlamaServerEngine {
    fn check_model(&self, model: &ModelDescriptor, freed_bytes: u64) -> Result<(), InferenceError> {
        self.checked(model, freed_bytes).map(drop)
    }

    /// The size of the model's file and of a conversation that fills the
    /// context window.
    fn held_bytes(&self) -> u64 {
        self.loaded.as_ref().map_or(0, |loaded| loaded.held_bytes)
    }

    /// Starts a server with the model, once checked: a refusal by these
    /// checks keeps the current model loaded. Then the current server is
    /// stopped before the new one starts, so the two never take memory at
    /// the same time: if loading fails, no model is loaded.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        let file = self.checked(model, 0)?;
        self.loaded = None;
        let server = self.start_server(model.path(), &file)?;
        self.loaded = Some(LoadedModel {
            descriptor: model.clone(),
            held_bytes: memory_taken_by(&file, server.model_settings().context_tokens),
            server,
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

    /// What the server found the model's chat template does.
    fn thinking_controls(&self) -> ThinkingControls {
        self.loaded
            .as_ref()
            .map(|loaded| loaded.server.thinking_controls())
            .unwrap_or_default()
    }

    fn settings(&self) -> Option<ModelSettings> {
        let loaded = self.loaded.as_ref()?;
        Some(loaded.server.model_settings().clone())
    }

    fn count_tokens(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
    ) -> Result<u32, InferenceError> {
        let loaded = self.loaded.as_mut().ok_or(InferenceError::NoModelLoaded)?;
        loaded.server.count_tokens(messages, params)
    }

    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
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
