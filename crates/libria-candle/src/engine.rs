use std::fmt;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use candle_core::safetensors::MmapedSafetensors;
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use libria_application::ports::{
    InferenceEngine, InferenceError, OnChunk, StopReason, SystemMemory, ThinkingControls,
};
use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat, Role};
use tokenizers::Tokenizer;

use crate::architecture::{Architecture, Model};
use crate::chat_template::{ChatTemplate, Rendering};
use crate::errors::{failure, from_candle};
use crate::folder::{
    CHAT_TEMPLATE, CONFIG, GENERATION_CONFIG, ModelFolder, TOKENIZER, TOKENIZER_CONFIG,
};
use crate::limits::ReplyBudget;
use crate::memory::{WeightsSize, check_fits, count, needed_bytes};
use crate::prompt::Prompt;
use crate::reasoning::{ReasoningSplitter, ReplyStart};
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
    loaded: Option<LoadedModel>,
}

impl CandleEngine {
    /// An engine with no model loaded yet, which will run the models it
    /// loads with `settings`, and ask `memory` how much the computer has to
    /// spare before loading one.
    pub fn new(settings: CandleSettings, memory: Box<dyn SystemMemory + Send>) -> Self {
        Self {
            settings,
            memory,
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
        let available = self.memory.available_bytes();
        // Only the weights could tell that this model needs a wider type.
        let dtype = files.architecture.dtype();
        check_fits(
            files.needed_bytes(self.context_size(&files), dtype),
            available.map(|bytes| bytes.saturating_add(to_be_freed)),
        )?;
        Ok(files)
    }

    /// The context window the model of `files` is given.
    fn context_size(&self, files: &ModelFiles) -> NonZeroU32 {
        limits::context_size(
            self.settings.context_size,
            files.architecture.trained_context(),
        )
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

    /// What was estimated when the model loaded.
    fn held_bytes(&self) -> u64 {
        self.loaded.as_ref().map_or(0, |loaded| loaded.needed_bytes)
    }

    /// Loads the model in the folder `model` names. Everything that can be
    /// checked without the weights is checked first, so that such a refusal
    /// keeps the current model loaded. Then the current model is unloaded,
    /// the memory to spare is measured again, now that it is known and not
    /// guessed, and the weights load, twice for a model whose numbers outgrow
    /// F16: if any of this fails, no model is loaded afterwards.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        let files = self.checked(model, 0)?;
        let context_size = self.context_size(&files);
        // The memory the current model takes is given back first, so that
        // it counts as memory to spare.
        self.loaded = None;
        check_fits(
            files.needed_bytes(context_size, files.architecture.dtype()),
            self.memory.available_bytes(),
        )?;
        self.loaded = Some(files.load(model, context_size, self.memory.as_ref())?);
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
        }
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
            .generate(messages, params, on_chunk)
    }
}

/// What a model folder holds, read and checked, its weights mapped into
/// memory but not loaded yet.
struct ModelFiles {
    architecture: Architecture,
    template: ChatTemplate,
    tokenizer: Tokenizer,
    stop_tokens: Vec<u32>,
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
            weights,
        })
    }

    /// The memory the model needs to load, its weights converted to `dtype`,
    /// and to write a reply that fills a window of `context_size` tokens.
    fn needed_bytes(&self, context_size: NonZeroU32, dtype: DType) -> u64 {
        let mut weights = WeightsSize::default();
        for (_, tensor) in self.weights.tensors() {
            let elements = tensor.shape().iter().copied().map(count).product();
            weights.add_tensor(elements, count(tensor.data().len()));
        }
        needed_bytes(
            weights,
            count(dtype.size_in_bytes()),
            self.architecture.attention(),
            u64::from(context_size.get()),
        )
    }

    /// What the model reads when it is first tried: the start of a
    /// conversation, laid out by its own template.
    fn sample_prompt(&self, context_size: NonZeroU32) -> Result<Vec<u32>, InferenceError> {
        let hello = Message::new(Role::User, "Hello")
            .map_err(|error| failure("the sample conversation cannot be written", error))?;
        let rendering = Rendering {
            thinking: true,
            with_reasoning: false,
        };
        let prompt = Prompt::new(&self.template, &[hello], rendering)?;
        let mut tokens = tokens_of(&self.tokenizer, prompt.text)?;
        tokens.truncate(usize::try_from(context_size.get()).unwrap_or(usize::MAX));
        Ok(tokens)
    }

    /// Loads the weights, converted to the architecture's type, on the
    /// device that runs the model, and tries it. When its numbers outgrow
    /// that type, loads them again in [`WIDE`], if `memory` has room.
    fn load(
        self,
        descriptor: &ModelDescriptor,
        context_size: NonZeroU32,
        memory: &dyn SystemMemory,
    ) -> Result<LoadedModel, InferenceError> {
        let dtype = self.architecture.dtype();
        let mut needed_bytes = self.needed_bytes(context_size, dtype);
        let wide_bytes = self.needed_bytes(context_size, WIDE);
        let sample = self.sample_prompt(context_size)?;
        let device = device::device();
        let weights = VarBuilder::from_backend(Box::new(self.weights), dtype, device.clone());
        let build = |weights| {
            self.architecture
                .build(weights)
                .map_err(from_candle("the weights cannot be loaded"))
        };
        let mut model = build(weights.clone())?;
        if !keeps_to_its_type(&mut model, &sample, &device)? {
            tracing::info!("the model's numbers outgrow {dtype:?}: loading it in {WIDE:?}");
            // Freed first: there may not be room for both.
            drop(model);
            needed_bytes = wide_bytes;
            check_fits(needed_bytes, memory.available_bytes())?;
            model = build(weights.set_dtype(WIDE))?;
        }
        Ok(LoadedModel {
            descriptor: descriptor.clone(),
            needed_bytes,
            model,
            device,
            template: self.template,
            tokenizer: self.tokenizer,
            stop_tokens: self.stop_tokens,
            context_size,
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
    let finite = device.with_context(|| all_finite(&scores_after(model, prompt, 0, device)?));
    model.forget();
    finite.map_err(from_candle("the model failed when first tried"))
}

/// The model's score for each token to come after `input`, whose first
/// token sits at `position`.
fn scores_after(
    model: &mut Model,
    input: &[u32],
    position: usize,
    device: &Device,
) -> candle_core::Result<Tensor> {
    let input = Tensor::new(input, device)?.unsqueeze(0)?;
    model
        .next_token_scores(&input, position)?
        .squeeze(0)?
        .squeeze(0)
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
    /// The memory it was estimated to need.
    needed_bytes: u64,
    model: Model,
    device: Device,
    template: ChatTemplate,
    tokenizer: Tokenizer,
    stop_tokens: Vec<u32>,
    context_size: NonZeroU32,
}

impl LoadedModel {
    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
        let (prompt, budget, start) = self.prompt(messages, params)?;
        let Self {
            model,
            device,
            tokenizer,
            stop_tokens,
            ..
        } = self;
        let mut sampler = sampling::sampler(params);
        let mut next_token = |input: &[u32], position: usize| {
            // candle runs the model's work on its own pool of threads, one
            // per physical core, once inside this context.
            device
                .with_context(|| {
                    let scores = scores_after(model, input, position, device)?;
                    // Sampled all the same, they would give token 0, "!"
                    // for many models, again and again.
                    if !all_finite(&scores)? {
                        candle_core::bail!("its numbers are too large for the type of its weights");
                    }
                    sampler.sample(&scores)
                })
                .map_err(from_candle("the model failed while writing"))
        };
        let decode = |tokens: &[u32]| {
            tokenizer
                .decode(tokens, true)
                .map_err(|error| failure("the reply cannot be decoded", error))
        };
        let written = generation::write_reply(
            &mut next_token,
            &prompt,
            budget,
            stop_tokens,
            &decode,
            ReasoningSplitter::new(start),
            on_chunk,
        );
        // What the model kept of this reply would only take memory: the
        // next one re-reads the whole conversation.
        model.forget();
        written
    }

    /// The tokens the model reads for `messages`, how long its reply may
    /// be, and where it starts. The reasoning of earlier replies is left
    /// out when the reply would then lack room: a few long ones fill the
    /// context window.
    fn prompt(
        &self,
        messages: &[Message],
        params: GenerationParams,
    ) -> Result<(Vec<u32>, ReplyBudget, ReplyStart), InferenceError> {
        let read = |with_reasoning: bool| {
            let rendering = Rendering {
                thinking: params.thinking,
                with_reasoning,
            };
            let prompt = Prompt::new(&self.template, messages, rendering)?;
            let tokens = tokens_of(&self.tokenizer, prompt.text)?;
            let budget = limits::reply_budget(tokens.len(), self.context_size, params.max_tokens)?;
            Ok((tokens, budget, prompt.start))
        };
        match read(true) {
            Ok(whole) if whole.1.spent == StopReason::MaxTokens => Ok(whole),
            Ok(_) | Err(InferenceError::ContextTooLong) => read(false),
            Err(other) => Err(other),
        }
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
