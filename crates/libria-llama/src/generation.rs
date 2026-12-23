use std::num::NonZeroU32;
use std::ops::ControlFlow;

use libria_application::ports::InferenceError;
use libria_domain::{GenerationParams, Seed};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;

use crate::backend::backend;
use crate::errors::IntoPortError;
use crate::limits::reply_budget;
use crate::utf8::Utf8Stream;

/// The id of the one sequence of tokens in the context: each reply has a
/// context of its own, holding a single conversation.
const SEQUENCE: i32 = 0;

/// Writes the reply that follows the `prompt` tokens, on `threads` CPU
/// threads, handing each piece of text to `on_chunk` as soon as it is
/// complete.
///
/// Stops on the model's end-of-generation token, after `max_tokens`, when
/// the context window is full, or as soon as `on_chunk` returns `Break`.
/// Returns [`InferenceError::ContextTooLong`] before any work when the
/// prompt does not fit in the context window.
pub(crate) fn write_reply(
    model: &LlamaModel,
    prompt: &[LlamaToken],
    context_size: NonZeroU32,
    threads: NonZeroU32,
    params: GenerationParams,
    on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
) -> Result<(), InferenceError> {
    let budget = reply_budget(prompt.len(), context_size, params.max_tokens)?;
    let context_params = context_params(context_size, threads);
    let mut reply = Reply::start(model, prompt, context_params, params)?;
    let vocab = model.vocab();
    let mut text = Utf8Stream::default();
    for written in 1..=budget {
        let token = reply.sample();
        if vocab.is_eog(token) {
            break;
        }
        // Control tokens are not text: render them as nothing.
        let piece = text.push(&vocab.token_to_piece(token, false, None));
        if send(on_chunk, &piece).is_break() {
            return Ok(());
        }
        // The last token allowed is not read back: nothing will follow it.
        if written < budget {
            reply.read(token)?;
        }
    }
    // The stream ends here whatever the caller answers, so its answer to
    // this last piece does not matter.
    let _ = send(on_chunk, &text.finish());
    Ok(())
}

/// How the context of a reply is made: a window of `context_size` tokens,
/// read and written on `threads` CPU threads.
fn context_params(context_size: NonZeroU32, threads: NonZeroU32) -> LlamaContextParams {
    // llama.cpp counts threads in an `i32`; no machine has more.
    let threads = i32::try_from(threads.get()).unwrap_or(i32::MAX);
    LlamaContextParams::default()
        .with_n_ctx(Some(context_size))
        // The prompt is read in one call, so a batch must be able to hold
        // as many tokens as the whole context window.
        .with_n_batch(context_size.get())
        // The writing, one token at a time, and the reading of the prompt
        // are both fastest with one thread per physical core.
        .with_n_threads(threads)
        .with_n_threads_batch(threads)
}

/// Hands a piece of text to the caller. Empty pieces are skipped: a token
/// that only starts a character has no text to show yet.
fn send(on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>, piece: &str) -> ControlFlow<()> {
    if piece.is_empty() {
        ControlFlow::Continue(())
    } else {
        on_chunk(piece)
    }
}

/// A reply being written: the model's working memory for this reply (its
/// context), the tokens it reads next, and the sampler that picks each
/// next token.
struct Reply<'model> {
    context: LlamaContext<'model>,
    batch: LlamaBatch<'static>,
    sampler: LlamaSampler,
    next_position: i32,
}

impl<'model> Reply<'model> {
    /// Opens a context for the model, made as `context_params` say, and
    /// has it read the whole prompt.
    fn start(
        model: &'model LlamaModel,
        prompt: &[LlamaToken],
        context_params: LlamaContextParams,
        params: GenerationParams,
    ) -> Result<Self, InferenceError> {
        let mut context = model
            .new_context(backend()?, context_params)
            .map_err(IntoPortError::into_port_error)?;
        // Room for at least one token, which is all the later reads need.
        let mut batch = LlamaBatch::new(prompt.len().max(1), 1);
        // Only the last prompt token needs its predictions computed.
        batch
            .add_sequence(prompt, SEQUENCE, false)
            .map_err(IntoPortError::into_port_error)?;
        context
            .decode(&mut batch)
            .map_err(IntoPortError::into_port_error)?;
        Ok(Self {
            context,
            batch,
            sampler: sampler(params),
            next_position: i32::try_from(prompt.len())
                .map_err(|_| InferenceError::ContextTooLong)?,
        })
    }

    /// Picks the next token from the model's predictions after the last
    /// token it read.
    fn sample(&mut self) -> LlamaToken {
        let last_read = self.batch.n_tokens() - 1;
        self.sampler.sample(&self.context, last_read)
    }

    /// Has the model read `token`, so that the token after it can be
    /// sampled.
    fn read(&mut self, token: LlamaToken) -> Result<(), InferenceError> {
        self.batch.clear();
        self.batch
            .add(token, self.next_position, &[SEQUENCE], true)
            .map_err(IntoPortError::into_port_error)?;
        self.context
            .decode(&mut self.batch)
            .map_err(IntoPortError::into_port_error)?;
        self.next_position = self
            .next_position
            .checked_add(1)
            .ok_or(InferenceError::ContextTooLong)?;
        Ok(())
    }
}

/// Picks each next token the way the settings ask: keep the likeliest
/// tokens up to `top_p`, sharpen or flatten them by the temperature, then
/// draw one at random. At temperature 0 only the likeliest token is left,
/// so the draw always picks it. A setting left out takes the domain's
/// default: this engine does not read what a file recommends.
fn sampler(params: GenerationParams) -> LlamaSampler {
    LlamaSampler::chain_simple([
        LlamaSampler::top_p(params.top_p.unwrap_or_default().value(), 1),
        LlamaSampler::temp(params.temperature.unwrap_or_default().value()),
        LlamaSampler::dist(llama_seed(params.seed)),
    ])
}

/// The seed as llama.cpp takes it, where [`Seed::RESERVED`] asks for a new
/// random seed.
fn llama_seed(seed: Seed) -> u32 {
    seed.value().unwrap_or(Seed::RESERVED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_random_seed_is_passed_as_the_value_llama_cpp_reads_as_random() {
        assert_eq!(llama_seed(Seed::random()), u32::MAX);
    }

    #[test]
    fn a_fixed_seed_is_passed_as_is() {
        assert_eq!(llama_seed(Seed::fixed(42).unwrap()), 42);
    }

    #[test]
    fn a_reply_reads_and_writes_on_the_threads_asked() {
        let size = NonZeroU32::new(4096).unwrap();
        let threads = NonZeroU32::new(12).unwrap();

        let params = context_params(size, threads);

        assert_eq!(params.n_threads(), 12);
        assert_eq!(params.n_threads_batch(), 12);
    }
}
