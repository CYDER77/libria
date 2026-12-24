//! The [`EngineRegistry`]: one inference engine per model format, behind
//! the [`InferenceEngine`] port, with one model in memory at a time.

use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat, ModelSettings};

use crate::ports::{InferenceEngine, InferenceError, OnChunk, StopReason, ThinkingControls};

/// The engine of each model format, used as one engine: a model is
/// loaded by the engine of its format, and replies come from the engine
/// that holds the model. Only one model is in memory at a time, whichever
/// engine holds it.
///
/// It is itself an [`InferenceEngine`], so the use cases that load models
/// and write replies take it as they take any engine.
///
/// The engines must be `Send`, so that the registry can move to the
/// thread that drives it.
#[derive(Default)]
pub struct EngineRegistry {
    engines: Vec<(ModelFormat, Box<dyn InferenceEngine + Send>)>,
}

impl EngineRegistry {
    /// Has `engine` run the models in `format`, in place of any engine
    /// registered for it before, which goes with the model it held.
    pub fn register(&mut self, format: ModelFormat, engine: Box<dyn InferenceEngine + Send>) {
        match self.engine_of(format) {
            Some(registered) => *registered = engine,
            None => self.engines.push((format, engine)),
        }
    }

    fn engine_of(&mut self, format: ModelFormat) -> Option<&mut Box<dyn InferenceEngine + Send>> {
        self.engines
            .iter_mut()
            .find(|(registered, _)| *registered == format)
            .map(|(_, engine)| engine)
    }

    /// The engine that holds the model loaded, if one does.
    fn holding(&mut self) -> Result<&mut Box<dyn InferenceEngine + Send>, InferenceError> {
        self.engines
            .iter_mut()
            .map(|(_, engine)| engine)
            .find(|engine| engine.loaded_model().is_some())
            .ok_or(InferenceError::NoModelLoaded)
    }

    /// Frees the model held by an engine of another format than `format`,
    /// so that the engine of `format` can load one without two models
    /// taking memory at the same time.
    fn unload_other_formats(&mut self, format: ModelFormat) {
        for (registered, engine) in &mut self.engines {
            if *registered != format && engine.loaded_model().is_some() {
                engine.unload_model();
            }
        }
    }
}

impl InferenceEngine for EngineRegistry {
    /// Asks the engine of the model's format, which counts as free what the
    /// other engines hold: they let go of their model before it loads.
    fn check_model(&self, model: &ModelDescriptor, freed_bytes: u64) -> Result<(), InferenceError> {
        let format = model.format();
        let (mut checking, mut freed_bytes) = (None, freed_bytes);
        for (registered, engine) in &self.engines {
            if *registered == format {
                checking = Some(engine);
            } else {
                freed_bytes = freed_bytes.saturating_add(engine.held_bytes());
            }
        }
        checking
            .ok_or(InferenceError::UnsupportedFormat)?
            .check_model(model, freed_bytes)
    }

    /// Loads `model` with the engine of its format. A model of the same
    /// format as the one loaded is left to that engine, which checks it
    /// itself before it lets go of its own. A model of another format is
    /// checked first, then loaded once the model loaded is freed: if it
    /// fails only then, no model is loaded. A format no engine runs is
    /// refused with [`InferenceError::UnsupportedFormat`], keeping the model
    /// loaded.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        let format = model.format();
        let held_by_another = self
            .engines
            .iter()
            .any(|(registered, engine)| *registered != format && engine.loaded_model().is_some());
        if held_by_another {
            self.check_model(model, 0)?;
            self.unload_other_formats(format);
        }
        self.engine_of(format)
            .ok_or(InferenceError::UnsupportedFormat)?
            .load_model(model)
    }

    fn held_bytes(&self) -> u64 {
        self.engines
            .iter()
            .map(|(_, engine)| engine.held_bytes())
            .fold(0, u64::saturating_add)
    }

    fn unload_model(&mut self) {
        for (_, engine) in &mut self.engines {
            engine.unload_model();
        }
    }

    fn loaded_model(&self) -> Option<&ModelDescriptor> {
        self.engines
            .iter()
            .find_map(|(_, engine)| engine.loaded_model())
    }

    /// Those of the engine that holds the model.
    fn thinking_controls(&self) -> ThinkingControls {
        self.engines
            .iter()
            .find(|(_, engine)| engine.loaded_model().is_some())
            .map(|(_, engine)| engine.thinking_controls())
            .unwrap_or_default()
    }

    /// Those of the engine that holds the model.
    fn settings(&self) -> Option<ModelSettings> {
        self.engines
            .iter()
            .find(|(_, engine)| engine.loaded_model().is_some())
            .and_then(|(_, engine)| engine.settings())
    }

    fn count_tokens(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
    ) -> Result<u32, InferenceError> {
        self.holding()?.count_tokens(messages, params)
    }

    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
        self.holding()?.generate(messages, params, on_chunk)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat, Reason, Role};

    use super::*;
    use crate::contract::inference_engine::EngineBench;
    use crate::fakes::{FakeEngine, FakeEngineBench};
    use crate::ports::NextStep;
    use crate::ports::{InferenceEngine, InferenceError};

    /// What the engines of a test were asked, in order, each line named
    /// after the engine.
    type Log = Arc<Mutex<Vec<String>>>;

    /// A fake engine that writes each load and unload in a log shared with
    /// the test, so the test sees the order across engines.
    struct LoggedEngine {
        name: &'static str,
        engine: FakeEngine,
        log: Log,
    }

    impl LoggedEngine {
        fn boxed(name: &'static str, engine: FakeEngine, log: &Log) -> Box<Self> {
            Box::new(Self {
                name,
                engine,
                log: Arc::clone(log),
            })
        }

        fn write(&self, line: String) {
            self.log
                .lock()
                .unwrap()
                .push(format!("{}: {line}", self.name));
        }
    }

    impl InferenceEngine for LoggedEngine {
        fn check_model(
            &self,
            model: &ModelDescriptor,
            freed_bytes: u64,
        ) -> Result<(), InferenceError> {
            self.write(format!(
                "check {}, {freed_bytes} bytes freed",
                model.display_name()
            ));
            self.engine.check_model(model, freed_bytes)
        }

        fn held_bytes(&self) -> u64 {
            self.engine.held_bytes()
        }

        fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
            self.write(format!("load {}", model.display_name()));
            self.engine.load_model(model)
        }

        fn unload_model(&mut self) {
            self.write("unload".to_owned());
            self.engine.unload_model();
        }

        fn loaded_model(&self) -> Option<&ModelDescriptor> {
            self.engine.loaded_model()
        }

        fn thinking_controls(&self) -> ThinkingControls {
            self.engine.thinking_controls()
        }

        fn settings(&self) -> Option<ModelSettings> {
            self.engine.settings()
        }

        fn count_tokens(
            &mut self,
            messages: &[Message],
            params: GenerationParams,
        ) -> Result<u32, InferenceError> {
            self.engine.count_tokens(messages, params)
        }

        fn generate(
            &mut self,
            messages: &[Message],
            params: GenerationParams,
            on_chunk: &mut OnChunk<'_>,
        ) -> Result<StopReason, InferenceError> {
            self.engine.generate(messages, params, on_chunk)
        }
    }

    fn gguf(name: &str) -> ModelDescriptor {
        ModelDescriptor::new(name, format!("/models/{name}.gguf"), ModelFormat::Gguf).unwrap()
    }

    fn safetensors(name: &str) -> ModelDescriptor {
        ModelDescriptor::new(name, format!("/models/{name}"), ModelFormat::Safetensors).unwrap()
    }

    /// A registry with a GGUF engine that answers "llama" and a
    /// safetensors one that answers "candle", both logging to `log`.
    fn registry(log: &Log) -> EngineRegistry {
        registry_with(log, FakeEngine::replying(&["candle"]))
    }

    /// The same, with `safetensors_engine` as the safetensors engine.
    fn registry_with(log: &Log, safetensors_engine: FakeEngine) -> EngineRegistry {
        let mut registry = EngineRegistry::default();
        registry.register(
            ModelFormat::Gguf,
            LoggedEngine::boxed("gguf", FakeEngine::replying(&["llama"]).holding(700), log),
        );
        registry.register(
            ModelFormat::Safetensors,
            LoggedEngine::boxed("safetensors", safetensors_engine, log),
        );
        registry
    }

    fn reply(engine: &mut impl InferenceEngine) -> Result<String, InferenceError> {
        let mut text = String::new();
        engine.generate(&[], GenerationParams::default(), &mut |_, chunk| {
            text.push_str(chunk);
            NextStep::GoOn
        })?;
        Ok(text)
    }

    fn lines(log: &Log) -> Vec<String> {
        log.lock().unwrap().clone()
    }

    #[test]
    fn a_model_is_loaded_and_run_by_the_engine_of_its_format() {
        let log = Log::default();
        let mut registry = registry(&log);

        assert_eq!(registry.load_model(&safetensors("qwen")), Ok(()));

        assert_eq!(registry.loaded_model(), Some(&safetensors("qwen")));
        assert_eq!(reply(&mut registry), Ok("candle".to_owned()));
        assert_eq!(lines(&log), ["safetensors: load qwen"]);
    }

    #[test]
    fn the_thinking_controls_are_those_of_the_model_loaded() {
        let controls = ThinkingControls {
            can_be_turned_off: true,
            can_be_ended: false,
            efforts: Vec::new(),
        };
        let log = Log::default();
        let mut registry = registry_with(
            &log,
            FakeEngine::default().thinking(&["Hmm"], controls.clone()),
        );
        assert_eq!(registry.thinking_controls(), ThinkingControls::default());

        registry.load_model(&safetensors("qwen")).unwrap();
        let of_the_thinker = registry.thinking_controls();
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(of_the_thinker, controls);
        assert_eq!(registry.thinking_controls(), ThinkingControls::default());
    }

    #[test]
    fn the_settings_are_those_of_the_model_loaded_and_its_engine_counts() {
        let log = Log::default();
        let small = FakeEngine::default().with_context_window(512);
        let mut registry = registry_with(&log, small);
        assert_eq!(registry.settings(), None);

        registry.load_model(&safetensors("qwen")).unwrap();
        let window = registry.settings().map(|settings| settings.context_tokens);
        let hello = [Message::new(Role::User, "Hello there").unwrap()];
        let counted = registry.count_tokens(&hello, GenerationParams::default());
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(window, Some(512));
        assert_eq!(counted, Ok(2));
        assert_eq!(registry.settings(), None);
    }

    #[test]
    fn a_model_of_another_format_is_loaded_once_the_model_loaded_is_unloaded() {
        let log = Log::default();
        let mut registry = registry(&log);
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(registry.load_model(&safetensors("qwen")), Ok(()));

        assert_eq!(
            lines(&log),
            [
                "gguf: load mistral",
                "safetensors: check qwen, 700 bytes freed",
                "gguf: unload",
                "safetensors: load qwen"
            ]
        );
        assert_eq!(registry.loaded_model(), Some(&safetensors("qwen")));
        assert_eq!(reply(&mut registry), Ok("candle".to_owned()));
    }

    #[test]
    fn a_model_of_the_same_format_is_left_to_its_engine_to_replace() {
        let log = Log::default();
        let mut registry = registry(&log);
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(registry.load_model(&gguf("llama")), Ok(()));

        assert_eq!(lines(&log), ["gguf: load mistral", "gguf: load llama"]);
        assert_eq!(registry.loaded_model(), Some(&gguf("llama")));
    }

    #[test]
    fn a_model_of_another_format_refused_before_it_loads_leaves_the_model_loaded() {
        let log = Log::default();
        let refusing = FakeEngine::default().refusing_to_load(
            safetensors("qwen").path(),
            InferenceError::from(Reason::NoChatTemplate),
        );
        let mut registry = registry_with(&log, refusing);
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(
            registry.load_model(&safetensors("qwen")),
            Err(Reason::NoChatTemplate.into())
        );

        assert_eq!(registry.loaded_model(), Some(&gguf("mistral")));
        assert_eq!(reply(&mut registry), Ok("llama".to_owned()));
        assert!(!lines(&log).contains(&"gguf: unload".to_owned()));
    }

    #[test]
    fn a_registry_checks_a_model_and_counts_the_memory_as_its_engines_do() {
        let log = Log::default();
        let mut registry = registry(&log);
        assert_eq!(registry.held_bytes(), 0);
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(registry.check_model(&safetensors("qwen"), 40), Ok(()));

        assert_eq!(registry.held_bytes(), 700);
        assert_eq!(
            lines(&log).last().unwrap(),
            "safetensors: check qwen, 740 bytes freed"
        );
    }

    #[test]
    fn a_failed_load_in_another_engine_leaves_no_model() {
        let log = Log::default();
        let failing = FakeEngine::failing_to_load(InferenceError::ModelNotFound);
        let mut registry = registry_with(&log, failing);
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(
            registry.load_model(&safetensors("qwen")),
            Err(InferenceError::ModelNotFound)
        );

        assert_eq!(registry.loaded_model(), None);
        assert_eq!(reply(&mut registry), Err(InferenceError::NoModelLoaded));
    }

    #[test]
    fn a_format_no_engine_runs_is_refused_and_the_model_loaded_stays() {
        let log = Log::default();
        let mut registry = EngineRegistry::default();
        registry.register(
            ModelFormat::Gguf,
            LoggedEngine::boxed("gguf", FakeEngine::replying(&["llama"]), &log),
        );
        registry.load_model(&gguf("mistral")).unwrap();

        assert_eq!(
            registry.load_model(&safetensors("qwen")),
            Err(InferenceError::UnsupportedFormat)
        );

        assert_eq!(lines(&log), ["gguf: load mistral"]);
        assert_eq!(registry.loaded_model(), Some(&gguf("mistral")));
    }

    #[test]
    fn unloading_unloads_every_engine() {
        let log = Log::default();
        let mut registry = registry(&log);
        registry.load_model(&gguf("mistral")).unwrap();

        registry.unload_model();

        assert_eq!(registry.loaded_model(), None);
        assert_eq!(reply(&mut registry), Err(InferenceError::NoModelLoaded));
    }

    #[test]
    fn registering_a_format_again_replaces_its_engine() {
        let log = Log::default();
        let mut registry = registry(&log);

        registry.register(
            ModelFormat::Safetensors,
            LoggedEngine::boxed("candle 2", FakeEngine::replying(&["candle 2"]), &log),
        );
        registry.load_model(&safetensors("qwen")).unwrap();

        assert_eq!(lines(&log), ["candle 2: load qwen"]);
        assert_eq!(reply(&mut registry), Ok("candle 2".to_owned()));
    }

    #[test]
    fn the_registry_can_be_moved_to_another_thread() {
        // The desktop app moves its engine to the thread that owns it.
        // This only compiles if the registry is `Send`.
        fn assert_send<T: Send>() {}
        assert_send::<EngineRegistry>();
    }

    /// A registry with the fake engine's bench as its GGUF engine, and no
    /// other: its foreign model is one no engine of the registry runs.
    struct RegistryBench(FakeEngineBench);

    impl EngineBench for RegistryBench {
        type Engine = EngineRegistry;

        fn engine(&mut self) -> EngineRegistry {
            let mut registry = EngineRegistry::default();
            registry.register(ModelFormat::Gguf, Box::new(self.0.engine()));
            registry
        }

        fn chat_model(&mut self) -> ModelDescriptor {
            self.0.chat_model()
        }

        fn missing_model(&mut self) -> ModelDescriptor {
            self.0.missing_model()
        }

        fn damaged_model(&mut self) -> ModelDescriptor {
            self.0.damaged_model()
        }

        fn foreign_model(&mut self) -> ModelDescriptor {
            safetensors("qwen")
        }
    }

    // A registry is an engine too: it follows the same rules.
    mod contract {
        crate::inference_engine_contract!(|| super::RegistryBench(crate::fakes::FakeEngineBench));
    }
}
