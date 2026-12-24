use libria_application::ports::{InferenceError, StopReason};
use libria_domain::MaxTokens;

/// How long a reply may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReplyBudget {
    /// The most tokens it may have.
    pub(crate) tokens: usize,
    /// Why it stops once it has them: the limit that is met first.
    pub(crate) spent: StopReason,
}

/// How many tokens the reply may have: what `max_tokens` allows, capped by
/// the room the prompt leaves in the context window. Returns
/// [`InferenceError::ContextTooLong`] when the prompt leaves no room at all.
pub(crate) fn reply_budget(
    prompt_tokens: usize,
    window: u32,
    max_tokens: MaxTokens,
) -> Result<ReplyBudget, InferenceError> {
    // A u32 always fits in a usize on the 32- and 64-bit targets we build.
    let tokens = usize::try_from(window).unwrap_or(usize::MAX);
    let max_tokens = usize::try_from(max_tokens.value()).unwrap_or(usize::MAX);
    let room = tokens
        .checked_sub(prompt_tokens)
        .filter(|room| *room > 0)
        .ok_or(InferenceError::ContextTooLong)?;
    Ok(if max_tokens <= room {
        ReplyBudget {
            tokens: max_tokens,
            spent: StopReason::MaxTokens,
        }
    } else {
        ReplyBudget {
            tokens: room,
            spent: StopReason::FullContext(window),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn max_tokens(value: u32) -> MaxTokens {
        MaxTokens::new(value).unwrap()
    }

    #[test]
    fn the_reply_gets_max_tokens_when_the_context_has_room_for_it() {
        assert_eq!(
            reply_budget(100, 4096, max_tokens(256)),
            Ok(ReplyBudget {
                tokens: 256,
                spent: StopReason::MaxTokens
            })
        );
    }

    #[test]
    fn the_reply_is_capped_by_the_room_left_after_the_prompt() {
        assert_eq!(
            reply_budget(4000, 4096, max_tokens(256)),
            Ok(ReplyBudget {
                tokens: 96,
                spent: StopReason::FullContext(4096)
            })
        );
    }

    #[test]
    fn a_reply_that_just_fits_is_ended_by_its_own_length() {
        let budget = reply_budget(3840, 4096, max_tokens(256)).unwrap();

        assert_eq!(budget.spent, StopReason::MaxTokens);
    }

    #[test]
    fn a_prompt_that_fills_the_context_window_is_too_long() {
        assert_eq!(
            reply_budget(4096, 4096, max_tokens(256)),
            Err(InferenceError::ContextTooLong)
        );
    }

    #[test]
    fn a_prompt_longer_than_the_context_window_is_too_long() {
        assert_eq!(
            reply_budget(5000, 4096, max_tokens(256)),
            Err(InferenceError::ContextTooLong)
        );
    }
}
