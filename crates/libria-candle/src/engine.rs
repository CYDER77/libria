use std::fmt;
use std::path::{Path, PathBuf};

use candle_core::safetensors::MmapedSafetensors;
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use libria_application::ports::{
    Clock, InferenceEngine, InferenceError, OnChunk, StopReason, SystemMemory, ThinkingControls,
};
use libria_domain::{
    GenerationParams, Message, ModelDescriptor, ModelFormat, ModelSettings, ReasoningEffort, Role,
    Timestamp,
};
use tokenizers::Tokenizer;

use crate::architecture::Architecture;
use crate::chat_template::{ChatTemplate, Rendering};
use crate::errors::{failure, from_candle};
use crate::folder::{
    CHAT_TEMPLATE, CONFIG, GENERATION_CONFIG, ModelFolder, TOKENIZER, TOKENIZER_CONFIG,
};
use crate::limits::ReplyBudget;
use crate::memory::{Needs, Room, WeightsSize, count};
use crate::network::Model;
use crate::prompt::Prompt;
use crate::reasoning::{ReasoningFormat, ReasoningSplitter, ReplyStart};
use crate::recommended::Recommended;
use crate::stop_tokens::stop_tokens;
use crate::{CandleSettings, device, generation, limits, sampling};

/// The type of the weights of a model whose numbers outgrow its
/// architecture's ([`Architecture::dtype`]): for twice the memory of F16, the
/// range of BF16, in which most models are trained.
const WIDE: DType = DType::F32;

/// Runs safetensors models with candle: the adapter behind the
/// application's [`InferenceEngine`] port for models in Hugging Face's
/// layout, a folder of files (ADR 0001).
///
/// Before a model loads, its folder is checked file by file and the memory
/// it needs is compared with what the computer has to spare, through the
/// [`SystemMemory`] port. Each reply re-reads the whole conversation, which
/// is simple and always correct; reusing the previous reply's work is a
/// later optimisation.
pub struct CandleEngine {
    settings: CandleSettings,
    memory: Box<dyn SystemMemory + Send>,
    clock: Box<dyn Clock + Send>,
    loaded: Option<LoadedModel>,
}

impl CandleEngine {
    /// An engine with no model loaded yet, which will run the models it
    /// loads with `settings`, ask `memory` how much the computer has to
    /// spare before loading one, and tell the date `clock` gives to the
    /// models whose chat template wants it.
    pub fn new(
        settings: CandleSettings,
        memory: Box<dyn SystemMemory + Send>,
        clock: Box<dyn Clock + Send>,
    ) -> Self {
        Self {
            settings,
            memory,
            clock,
            loaded: None,
        }
    }
}

impl CandleEngine {
    /// The files of `model`, once found able to run: the folder's files,
    /// the architecture, the chat template, the tokenizer, the weights'
    /// headers, and the memory it needs, compared with what will be free
    /// once this engine's model and `freed_bytes` more are given back.
    fn checked(
        &self,
        model: &ModelDescriptor,
        freed_bytes: u64,
    ) -> Result<ModelFiles, InferenceError> {
        match model.format() {
            ModelFormat::Safetensors => {}
            ModelFormat::Gguf => return Err(InferenceError::UnsupportedFormat),
        }
        let files = ModelFiles::read(model.path())?;
        let to_be_freed = self.held_bytes().saturating_add(freed_bytes);
        let room = Room::in_memory(self.memory.as_ref()).with(to_be_freed);
        // Only the weights could tell that this model needs a wider type.
        files
            .needs(files.architecture.dtype())
            .window(self.settings.context_size, room)?;
        Ok(files)
    }
}

impl fmt::Debug for CandleEngine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CandleEngine")
            .field("settings", &self.settings)
            .field("loaded_model", &self.loaded_model())
            .finish_non_exhaustive()
    }
}

impl InferenceEngine for CandleEngine {
    fn check_model(&self, model: &ModelDescriptor, freed_bytes: u64) -> Result<(), InferenceError> {
        self.checked(model, freed_bytes).map(drop)
    }

    /// The model's weights: a conversation takes memory only while a reply
    /// is written.
    fn held_bytes(&self) -> u64 {
        self.loaded.as_ref().map_or(0, |loaded| loaded.held_bytes)
    }

    /// Loads the model in the folder `model` names. Everything that can be
    /// checked without the weights is checked first, so that such a refusal
    /// keeps the current model loaded. Then the current model is unloaded,
    /// the memory to spare is measured again, now that it is known and not
    /// guessed, and the weights load, twice for a model whose numbers outgrow
    /// F16: if any of this fails, no model is loaded afterwards.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        let files = self.checked(model, 0)?;
        // The memory the current model takes is given back first, so that
        // it counts as memory to spare.
        self.loaded = None;
        self.loaded = Some(files.load(model, self.settings, self.memory.as_ref())?);
        Ok(())
    }

    /// Drops the model, which frees its memory.
    fn unload_model(&mut self) {
        self.loaded = None;
    }

    fn loaded_model(&self) -> Option<&ModelDescriptor> {
        self.loaded.as_ref().map(|loaded| &loaded.descriptor)
    }

    /// What the model's chat template can tell it. Its reasoning cannot be
    /// ended on demand yet.
    fn thinking_controls(&self) -> ThinkingControls {
        ThinkingControls {
            can_be_turned_off: self
                .loaded
                .as_ref()
                .is_some_and(|loaded| loaded.template.obeys_thinking()),
            can_be_ended: false,
            efforts: self
                .loaded
                .as_ref()
                .map(|loaded| loaded.template.efforts().to_vec())
                .unwrap_or_default(),
        }
    }

    fn settings(&self) -> Option<ModelSettings> {
        self.loaded.as_ref().map(LoadedModel::settings)
    }

    fn count_tokens(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
    ) -> Result<u32, InferenceError> {
        self.loaded
            .as_ref()
            .ok_or(InferenceError::NoModelLoaded)?
            .count_tokens(messages, params, self.clock.now())
    }

    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
        self.loaded
            .as_mut()
            .ok_or(InferenceError::NoModelLoaded)?
            .generate(messages, params, self.clock.now(), on_chunk)
    }
}

/// What a model folder holds, read and checked, its weights mapped into
/// memory but not loaded yet.
struct ModelFiles {
    architecture: Architecture,
    template: ChatTemplate,
    tokenizer: Tokenizer,
    stop_tokens: Vec<u32>,
    recommended: Recommended,
    weights: MmapedSafetensors,
}

impl ModelFiles {
    /// Reads the model folder at `path` and checks every file of it, the
    /// weights' headers included.
    fn read(path: &Path) -> Result<Self, InferenceError> {
        let folder = ModelFolder::open(path)?;
        let config = folder.read(CONFIG)?;
        let architecture = Architecture::from_config(&config)?;
        let template = ChatTemplate::from_files(
            &folder.read(TOKENIZER_CONFIG)?,
            folder.read_optional(CHAT_TEMPLATE)?,
        )?;
        let tokenizer = Tokenizer::from_file(folder.path_of(TOKENIZER))
            .map_err(|error| failure(&format!("{TOKENIZER} cannot be read"), error))?;
        let eos_token = template
            .eos_token()
            .and_then(|token| tokenizer.token_to_id(token));
        let generation_config = folder.read_optional(GENERATION_CONFIG)?;
        let stop_tokens = stop_tokens(&config, generation_config.as_deref(), eos_token)?;
        let weights = map_weights(folder.weights())?;
        Ok(Self {
            architecture,
            template,
            tokenizer,
            stop_tokens,
            recommended: Recommended::read(generation_config.as_deref())?,
            weights,
        })
    }

    /// The memory the model needs, its weights converted to `dtype`.
    fn needs(&self, dtype: DType) -> Needs {
        let mut weights = WeightsSize::default();
        let tensors = self.weights.tensors();
        let names: Vec<String> = tensors.iter().map(|(name, _)| name.clone()).collect();
        let reads = Architecture::reads(&names);
        for (_, tensor) in tensors.iter().filter(|(name, _)| reads(name)) {
            let elements = tensor.shape().iter().copied().map(count).product();
            weights.add_tensor(elements, count(tensor.data().len()));
        }
        Needs::new(
            weights,
            count(dtype.size_in_bytes()),
            self.architecture.attention(),
            self.architecture.trained_context(),
        )
    }

    /// What the model reads when it is first tried: the start of a
    /// conversation, laid out by its own template, up to `window` tokens.
    fn sample_prompt(&self, window: u32) -> Result<Vec<u32>, InferenceError> {
        let hello = Message::new(Role::User, "Hello")
            .map_err(|error| failure("the sample conversation cannot be written", error))?;
        let rendering = Rendering {
            thinking: true,
            effort: ReasoningEffort::default(),
            with_reasoning: false,
            // The date changes nothing to what the trial looks for.
            now: Timestamp::from_unix_millis(0),
        };
        let prompt = Prompt::new(&self.template, &[hello], rendering)?;
        let mut tokens = tokens_of(&self.tokenizer, prompt.text)?;
        // The network cannot place a token further on.
        tokens.truncate(usize::try_from(window).unwrap_or(usize::MAX));
        Ok(tokens)
    }

    /// Loads the weights, converted to the architecture's type, on the
    /// device that runs the model, and tries it. When its numbers outgrow
    /// that type, loads them again in [`WIDE`]. Each time, the window is the
    /// one `settings` ask for or that `memory` has room for now.
    fn load(
        self,
        descriptor: &ModelDescriptor,
        settings: CandleSettings,
        memory: &dyn SystemMemory,
    ) -> Result<LoadedModel, InferenceError> {
        let dtype = self.architecture.dtype();
        let wide_needs = self.needs(WIDE);
        let mut needs = self.needs(dtype);
        let window = |needs: &Needs| needs.window(settings.context_size, Room::in_memory(memory));
        let mut context_tokens = window(&needs)?;
        let sample = self.sample_prompt(context_tokens)?;
        let device = device::device();
        let weights = VarBuilder::from_backend(Box::new(self.weights), dtype, device.clone());
        let build = |weights: &VarBuilder, window| {
            self.architecture
                .build(weights, window)
                .map_err(from_candle("the weights cannot be loaded"))
        };
        let mut model = build(&weights, context_tokens)?;
        if !keeps_to_its_type(&mut model, &sample, &device)? {
            tracing::info!("the model's numbers outgrow {dtype:?}: loading it in {WIDE:?}");
            // Freed first: there may not be room for both.
            drop(model);
            needs = wide_needs;
            context_tokens = window(&needs)?;
            model = build(&weights.set_dtype(WIDE), context_tokens)?;
        }
        Ok(LoadedModel {
            descriptor: descriptor.clone(),
            held_bytes: needs.weights_bytes,
            model,
            device,
            template: self.template,
            tokenizer: self.tokenizer,
            stop_tokens: self.stop_tokens,
            recommended: self.recommended,
            context_tokens,
            trained_tokens: needs.conversation.trained_context,
        })
    }
}

/// Whether every score `model` gives after reading `prompt` is a number: one
/// too large for the type of its weights turns them all into NaN.
fn keeps_to_its_type(
    model: &mut Model,
    prompt: &[u32],
    device: &Device,
) -> Result<bool, InferenceError> {
    let finite = device.with_context(|| all_finite(&model.next_token_scores(prompt, 0, device)?));
    model.forget();
    finite.map_err(from_candle("the model failed when first tried"))
}

/// Whether `scores` holds neither NaN nor an infinity: a sum keeps both.
fn all_finite(scores: &Tensor) -> candle_core::Result<bool> {
    let sum = scores.to_dtype(DType::F32)?.sum_all()?;
    Ok(sum.to_scalar::<f32>()?.is_finite())
}

/// The tokens of `prompt`, a text laid out by a chat template.
fn tokens_of(tokenizer: &Tokenizer, prompt: String) -> Result<Vec<u32>, InferenceError> {
    // The template writes markers such as `<|im_start|>`, which the
    // tokenizer reads as the special tokens they stand for; it adds no
    // start-of-text token of its own, since the template writes it when the
    // model wants one.
    let encoding = tokenizer
        .encode(prompt, false)
        .map_err(|error| failure("the conversation cannot be tokenized", error))?;
    let tokens = encoding.get_ids().to_vec();
    if tokens.is_empty() {
        return Err(InferenceError::EngineFailure(
            "the chat template wrote an empty prompt".to_owned(),
        ));
    }
    Ok(tokens)
}

/// Maps the weights files into memory, which reads only their headers:
/// the weights themselves are read as the model loads, and their pages
/// stay the system's to drop.
#[allow(unsafe_code)]
fn map_weights(files: &[PathBuf]) -> Result<MmapedSafetensors, InferenceError> {
    // SAFETY: a mapped file must not change while it is mapped, or what
    // candle reads would change under it (and the process would stop with
    // SIGBUS if the file shrank). The mapping lives only until the model
    // has loaded, a few seconds; LibrIA never writes to a model's files
    // once they are complete, and another program would have to rewrite
    // them in those seconds. llama.cpp takes the same risk with GGUF
    // files; ADR 0001 accepts it.
    unsafe { MmapedSafetensors::multi(files) }.map_err(from_candle("the weights cannot be read"))
}

/// A model in memory, with what it needs to write replies, and the
/// description it was loaded from.
struct LoadedModel {
    descriptor: ModelDescriptor,
    /// The memory its weights take.
    held_bytes: u64,
    model: Model,
    device: Device,
    template: ChatTemplate,
    tokenizer: Tokenizer,
    stop_tokens: Vec<u32>,
    recommended: Recommended,
    /// The size of its context window.
    context_tokens: u32,
    trained_tokens: Option<u32>,
}

impl LoadedModel {
    fn settings(&self) -> ModelSettings {
        ModelSettings {
            context_tokens: self.context_tokens,
            trained_tokens: self.trained_tokens,
            reasons: self.template.writes_reasoning(),
            sampling: self.recommended.values(),
        }
    }

    fn count_tokens(
        &self,
        messages: &[Message],
        params: GenerationParams,
        now: Timestamp,
    ) -> Result<u32, InferenceError> {
        let (prompt, _) = self.prompt(messages, params, now)?;
        Ok(u32::try_from(prompt.len()).unwrap_or(u32::MAX))
    }

    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        now: Timestamp,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
        let (prompt, start) = self.prompt(messages, params, now)?;
        let budget = self.reply_budget(&prompt, params)?;
        let Self {
            model,
            device,
            template,
            tokenizer,
            stop_tokens,
            recommended,
            ..
        } = self;
        let format = template.reasoning_format();
        let mut sampler = sampling::sampler(params, recommended);
        let mut next_token = |input: &[u32], position: usize| {
            // candle runs the model's work on its own pool of threads, one
            // per physical core, once inside this context.
            device
                .with_context(|| {
                    let scores = model.next_token_scores(input, position, device)?;
                    // Sampled all the same, they would give token 0, "!"
                    // for many models, again and again.
                    if !all_finite(&scores)? {
                        candle_core::bail!("its numbers are too large for the type of its weights");
                    }
                    sampler.sample(&scores)
                })
                .map_err(from_candle("the model failed while writing"))
        };
        // Some of the marks are special tokens, which are otherwise no text.
        let leaves_out_marks = format == ReasoningFormat::Tagged;
        let decode = |tokens: &[u32]| {
            tokenizer
                .decode(tokens, leaves_out_marks)
                .map_err(|error| failure("the reply cannot be decoded", error))
        };
        let written = generation::write_reply(
            &mut next_token,
            &prompt,
            budget,
            stop_tokens,
            &decode,
            ReasoningSplitter::new(format, start),
            on_chunk,
        );
        // What the model kept of this reply would only take memory: the
        // next one re-reads the whole conversation.
        model.forget();
        written
    }

    /// The tokens the model reads for `messages`, and where its reply
    /// starts. The reasoning of earlier replies is left out when the reply
    /// would then lack room: a few long ones fill the context window.
    fn prompt(
        &self,
        messages: &[Message],
        params: GenerationParams,
        now: Timestamp,
    ) -> Result<(Vec<u32>, ReplyStart), InferenceError> {
        let read = |with_reasoning: bool| {
            let rendering = Rendering {
                thinking: params.thinking.enabled,
                effort: params.thinking.effort,
                with_reasoning,
                now,
            };
            let prompt = Prompt::new(&self.template, messages, rendering)?;
            Ok((tokens_of(&self.tokenizer, prompt.text)?, prompt.start))
        };
        let whole = read(true)?;
        let budget = self.reply_budget(&whole.0, params);
        if budget.is_ok_and(|budget| budget.spent == StopReason::MaxTokens) {
            Ok(whole)
        } else {
            read(false)
        }
    }

    /// How long the reply to `prompt` may be.
    fn reply_budget(
        &self,
        prompt: &[u32],
        params: GenerationParams,
    ) -> Result<ReplyBudget, InferenceError> {
        limits::reply_budget(prompt.len(), self.context_tokens, params.max_tokens)
    }
}

#[cfg(test)]
mod tests {
    // The rules every engine follows are checked by the `InferenceEngine`
    // contract, in tests/contract.rs, and what candle's engine does beyond
    // them on tiny models, in tests/engine.rs.
    use super::*;

    #[test]
    fn the_engine_can_be_moved_to_another_thread() {
        // The desktop app moves the engine to the engine thread that owns
        // it, which needs the engine to be `Send`. This only compiles if it
        // is.
        fn assert_send<T: Send>() {}
        assert_send::<CandleEngine>();
    }
}
