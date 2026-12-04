use std::num::NonZeroU32;

use libria_application::ports::InferenceError;
use libria_domain::MaxTokens;

/// The context window to open for a model: the size the user asked for,
/// but never more than the model was trained on (`max_position_embeddings`
/// in its config), since a model reads text beyond that length poorly and
/// candle's models cannot place a token past it.
pub(crate) fn context_size(requested: NonZeroU32, trained: usize) -> NonZeroU32 {
    let trained = u32::try_from(trained).unwrap_or(u32::MAX);
    match NonZeroU32::new(trained) {
        Some(trained) => requested.min(trained),
        None => requested,
    }
}

/// How many tokens the reply may have: what `max_tokens` allows, capped by
/// the room the prompt leaves in the context window. Returns
/// [`InferenceError::ContextTooLong`] when the prompt leaves no room at all.
pub(crate) fn reply_budget(
    prompt_tokens: usize,
    context_size: NonZeroU32,
    max_tokens: MaxTokens,
) -> Result<usize, InferenceError> {
    // A u32 always fits in a usize on the 32- and 64-bit targets we build.
    let context_size = usize::try_from(context_size.get()).unwrap_or(usize::MAX);
    let max_tokens = usize::try_from(max_tokens.value()).unwrap_or(usize::MAX);
    let room = context_size
        .checked_sub(prompt_tokens)
        .filter(|room| *room > 0)
        .ok_or(InferenceError::ContextTooLong)?;
    Ok(room.min(max_tokens))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(value: u32) -> NonZeroU32 {
        NonZeroU32::new(value).unwrap()
    }

    fn max_tokens(value: u32) -> MaxTokens {
        MaxTokens::new(value).unwrap()
    }

    #[test]
    fn the_requested_context_is_used_when_the_model_was_trained_on_more() {
        assert_eq!(context_size(size(4096), 32_768), size(4096));
    }

    #[test]
    fn the_context_is_capped_at_the_length_the_model_was_trained_on() {
        assert_eq!(context_size(size(4096), 2048), size(2048));
    }

    #[test]
    fn the_requested_context_is_used_when_the_training_length_is_unknown() {
        assert_eq!(context_size(size(4096), 0), size(4096));
    }

    #[test]
    fn the_reply_gets_max_tokens_when_the_context_has_room_for_it() {
        assert_eq!(reply_budget(100, size(4096), max_tokens(256)), Ok(256));
    }

    #[test]
    fn the_reply_is_capped_by_the_room_left_after_the_prompt() {
        assert_eq!(reply_budget(4000, size(4096), max_tokens(256)), Ok(96));
    }

    #[test]
    fn a_prompt_that_fills_the_context_window_is_too_long() {
        assert_eq!(
            reply_budget(4096, size(4096), max_tokens(256)),
            Err(InferenceError::ContextTooLong)
        );
    }

    #[test]
    fn a_prompt_longer_than_the_context_window_is_too_long() {
        assert_eq!(
            reply_budget(5000, size(4096), max_tokens(256)),
            Err(InferenceError::ContextTooLong)
        );
    }
}
