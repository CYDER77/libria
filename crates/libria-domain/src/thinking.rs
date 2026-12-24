use crate::MaxTokens;

/// How hard a model is asked to think before it answers, when it knows such
/// levels: the harder, the longer the wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ReasoningEffort {
    /// As little as it can. The default: some models think at their hardest
    /// when they are told nothing, over a minute for a simple question
    /// (Muse Glimmer on an integrated graphics chip).
    #[default]
    Low,
    /// Between the two.
    Medium,
    /// For a hard question.
    High,
}

impl ReasoningEffort {
    /// What to ask of a model that knows only the levels `offered`: this one,
    /// or the hardest below it, or else the easiest. `None` when it knows
    /// none.
    pub fn nearest_among(self, offered: &[Self]) -> Option<Self> {
        let below = offered.iter().filter(|level| **level <= self).max();
        below.or_else(|| offered.iter().min()).copied()
    }
}

/// How long a model may think before it is made to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReasoningLimit {
    /// For a quick answer.
    Short,
    /// Room for an ordinary reasoning.
    #[default]
    Medium,
    /// For a hard question: many minutes on a slow computer.
    Long,
}

impl ReasoningLimit {
    /// The most tokens the reasoning may take in a reply of `longest_reply`
    /// tokens at most. Never over half of it: the reasoning counts in the
    /// length of the reply, which could leave no room for the answer.
    ///
    /// Fixed numbers, not shares of the window: what a large window changes
    /// is not how long the user is ready to wait. A computer that writes 7
    /// tokens a second takes 5 minutes for the 2,048 of `Medium`.
    pub fn tokens(self, longest_reply: MaxTokens) -> u32 {
        let most = match self {
            Self::Short => 1_024,
            Self::Medium => 2_048,
            Self::Long => 4_096,
        };
        most.min(longest_reply.value() / 2)
    }
}

/// The user's choice of how the model thinks in a conversation.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThinkingChoice {
    /// Whether it thinks before it answers. A model that always does ignores
    /// it.
    pub enabled: bool,
    /// How hard, for a model that knows such levels.
    pub effort: ReasoningEffort,
    /// How long at most, for a model whose reasoning can be ended.
    pub limit: ReasoningLimit,
}

impl Default for ThinkingChoice {
    /// Thinks, but not for long: the user asks for more when it is worth the
    /// wait.
    fn default() -> Self {
        Self {
            enabled: true,
            effort: ReasoningEffort::default(),
            limit: ReasoningLimit::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ReasoningEffort::{High, Low, Medium};

    #[test]
    fn a_model_thinks_as_little_as_it_can_unless_asked_for_more() {
        let choice = ThinkingChoice::default();

        assert!(choice.enabled);
        assert_eq!(choice.effort, Low);
        assert_eq!(choice.limit, ReasoningLimit::Medium);
    }

    #[test]
    fn a_level_the_model_does_not_know_becomes_the_nearest_it_does() {
        assert_eq!(Medium.nearest_among(&[Low, Medium, High]), Some(Medium));
        assert_eq!(Medium.nearest_among(&[High, Low]), Some(Low));
        assert_eq!(Low.nearest_among(&[High, Medium]), Some(Medium));
        assert_eq!(High.nearest_among(&[]), None);
    }

    #[test]
    fn a_reasoning_ends_after_a_fixed_number_of_tokens() {
        let reply = MaxTokens::new(16_384).unwrap();

        assert_eq!(ReasoningLimit::Short.tokens(reply), 1_024);
        assert_eq!(ReasoningLimit::Medium.tokens(reply), 2_048);
        assert_eq!(ReasoningLimit::Long.tokens(reply), 4_096);
    }

    #[test]
    fn a_reasoning_leaves_half_of_a_short_reply_to_the_answer() {
        let reply = MaxTokens::new(3_000).unwrap();

        assert_eq!(ReasoningLimit::Short.tokens(reply), 1_024);
        assert_eq!(ReasoningLimit::Medium.tokens(reply), 1_500);
        assert_eq!(ReasoningLimit::Long.tokens(reply), 1_500);
    }
}
