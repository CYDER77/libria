use crate::DomainError;

/// The settings that steer how the model writes a reply.
///
/// The fields are public because each one is already valid by its type and
/// no rule links them, so any combination is valid. Change one setting and
/// keep the others with:
/// `GenerationParams { temperature: Some(Temperature::new(0.2)?), ..Default::default() }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenerationParams {
    /// How random the choice of the next token is. `None`, the default,
    /// when the user asked for nothing: the engine then uses what the model
    /// recommends, if it can tell, or [`Temperature::DEFAULT`].
    pub temperature: Option<Temperature>,
    /// The share of probable tokens the model chooses from. `None` as for
    /// the temperature, with [`TopP::DEFAULT`].
    pub top_p: Option<TopP>,
    /// The most tokens one reply may have, its reasoning included.
    pub max_tokens: MaxTokens,
    /// Whether replies are reproducible.
    pub seed: Seed,
    /// Whether the model may think before it answers, for the models that
    /// can be told not to; the others do as they always do.
    pub thinking: bool,
}

impl Default for GenerationParams {
    fn default() -> Self {
        Self {
            temperature: None,
            top_p: None,
            max_tokens: MaxTokens::default(),
            seed: Seed::default(),
            thinking: true,
        }
    }
}

/// What the user chose for the replies: each setting left out is LibrIA's to
/// fill, with what the model recommends or what suits it. The default leaves
/// everything out.
///
/// The fields are public because each one is already valid by its type and
/// no rule links them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ReplyChoices {
    /// How random the choice of the next token is.
    pub temperature: Option<Temperature>,
    /// The share of probable tokens the model chooses from.
    pub top_p: Option<TopP>,
    /// The most tokens one reply may have, its reasoning included.
    pub max_tokens: Option<MaxTokens>,
    /// Whether replies are reproducible.
    pub seed: Seed,
}

/// How random the model's choice of the next token is.
///
/// Valid range: 0.0 to 2.0, both included. At 0 the model always picks the
/// most likely token, so its output is deterministic; above 2 the text is
/// mostly noise. Default: 0.8, a common balance between focus and variety.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Temperature(f32);

impl Temperature {
    /// Lowest accepted temperature.
    pub const MIN: f32 = 0.0;
    /// Highest accepted temperature.
    pub const MAX: f32 = 2.0;
    /// Temperature used when neither the user nor the model says one.
    pub const DEFAULT: f32 = 0.8;

    /// Returns the temperature, or [`DomainError::InvalidTemperature`] when
    /// `value` is outside the valid range or is NaN.
    pub fn new(value: f32) -> Result<Self, DomainError> {
        // Every comparison with NaN is false, so `contains` rejects it too.
        if (Self::MIN..=Self::MAX).contains(&value) {
            Ok(Self(value))
        } else {
            Err(DomainError::InvalidTemperature)
        }
    }

    /// The temperature as a number, for the inference engine.
    pub fn value(self) -> f32 {
        self.0
    }
}

impl Default for Temperature {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

/// Nucleus sampling: the model only picks among the most likely tokens
/// whose probabilities add up to this share.
///
/// Valid range: above 0.0 (excluded, as nothing would be kept) up to 1.0
/// (included, which turns the filter off). Default: 0.95, the llama.cpp
/// default, which trims only very unlikely tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopP(f32);

impl TopP {
    /// Highest accepted value; it keeps every token.
    pub const MAX: f32 = 1.0;
    /// Value used when neither the user nor the model says one.
    pub const DEFAULT: f32 = 0.95;

    /// Returns the top_p, or [`DomainError::InvalidTopP`] when `value` is
    /// zero or below, above one, or NaN.
    pub fn new(value: f32) -> Result<Self, DomainError> {
        // Written so that NaN, for which both comparisons are false, fails.
        if value > 0.0 && value <= Self::MAX {
            Ok(Self(value))
        } else {
            Err(DomainError::InvalidTopP)
        }
    }

    /// The top_p as a number, for the inference engine.
    pub fn value(self) -> f32 {
        self.0
    }
}

impl Default for TopP {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

/// The most tokens the model may generate for one reply; generation stops
/// there even if the reply is unfinished.
///
/// Valid range: 1 or more. The real upper limit is the room left in the
/// model's context window, which the inference adapter knows. What suits a
/// window is [`MaxTokens::for_window`]; the default, 2048, is for a model
/// whose window is not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaxTokens(u32);

impl MaxTokens {
    /// Lowest accepted value.
    pub const MIN: u32 = 1;
    /// Value used when the user sets none.
    pub const DEFAULT: u32 = 2048;

    /// Returns the limit, or [`DomainError::InvalidMaxTokens`] when `value`
    /// is zero.
    pub fn new(value: u32) -> Result<Self, DomainError> {
        if value >= Self::MIN {
            Ok(Self(value))
        } else {
            Err(DomainError::InvalidMaxTokens)
        }
    }

    /// The longest reply that suits a context window of `window` tokens: a
    /// share of it, so that a conversation has room for several, more for a
    /// model that `reasons`, whose reasoning counts in the reply. Capped, as
    /// a model that goes round in circles would otherwise fill a large window
    /// before it stops.
    pub fn for_window(window: u32, reasons: bool) -> Self {
        let (share, most) = if reasons { (2, 16_384) } else { (4, 8_192) };
        Self((window / share).clamp(Self::MIN, most))
    }

    /// The limit as a number, for the inference engine.
    pub fn value(self) -> u32 {
        self.0
    }
}

impl Default for MaxTokens {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

/// The starting point of the model's random choices. The same fixed seed,
/// model, prompt and settings give the same reply, which helps reproduce
/// and compare results.
///
/// Valid range: random (the default, a new seed for each reply) or a fixed
/// value from 0 to `u32::MAX - 1`. [`Seed::RESERVED`] is refused because
/// llama.cpp reads it as "pick a random seed", which would silently break
/// reproducibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seed(Option<u32>);

impl Seed {
    /// The one value a fixed seed cannot take.
    pub const RESERVED: u32 = u32::MAX;

    /// A seed that changes for each reply.
    pub fn random() -> Self {
        Self(None)
    }

    /// A seed that stays the same, or [`DomainError::ReservedSeed`] when
    /// `value` is [`Seed::RESERVED`].
    pub fn fixed(value: u32) -> Result<Self, DomainError> {
        if value == Self::RESERVED {
            Err(DomainError::ReservedSeed)
        } else {
            Ok(Self(Some(value)))
        }
    }

    /// The fixed value, or `None` when the seed is random.
    pub fn value(self) -> Option<u32> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temperature_from_zero_to_two_is_accepted() {
        for value in [0.0, 0.7, 2.0] {
            assert_eq!(Temperature::new(value).map(Temperature::value), Ok(value));
        }
    }

    #[test]
    fn a_temperature_outside_zero_to_two_or_nan_is_rejected() {
        for value in [-0.1, 2.1, f32::NAN] {
            assert_eq!(
                Temperature::new(value),
                Err(DomainError::InvalidTemperature)
            );
        }
    }

    #[test]
    fn the_default_temperature_is_0_8() {
        assert_eq!(Temperature::default().value(), 0.8);
    }

    #[test]
    fn a_top_p_above_zero_and_up_to_one_is_accepted() {
        for value in [f32::MIN_POSITIVE, 0.5, 1.0] {
            assert_eq!(TopP::new(value).map(TopP::value), Ok(value));
        }
    }

    #[test]
    fn a_top_p_of_zero_above_one_or_nan_is_rejected() {
        for value in [0.0, -0.5, 1.1, f32::NAN] {
            assert_eq!(TopP::new(value), Err(DomainError::InvalidTopP));
        }
    }

    #[test]
    fn the_default_top_p_is_0_95() {
        assert_eq!(TopP::default().value(), 0.95);
    }

    #[test]
    fn max_tokens_of_one_or_more_is_accepted() {
        for value in [1, 4096, u32::MAX] {
            assert_eq!(MaxTokens::new(value).map(MaxTokens::value), Ok(value));
        }
    }

    #[test]
    fn max_tokens_of_zero_is_rejected() {
        assert_eq!(MaxTokens::new(0), Err(DomainError::InvalidMaxTokens));
    }

    #[test]
    fn the_default_max_tokens_is_2048() {
        assert_eq!(MaxTokens::default().value(), 2048);
    }

    #[test]
    fn a_reply_takes_a_quarter_of_the_window_and_half_for_a_model_that_reasons() {
        assert_eq!(MaxTokens::for_window(16_384, false).value(), 4_096);
        assert_eq!(MaxTokens::for_window(16_384, true).value(), 8_192);
        assert_eq!(MaxTokens::for_window(4_096, false).value(), 1_024);
    }

    #[test]
    fn a_reply_does_not_grow_without_end_with_the_window() {
        assert_eq!(MaxTokens::for_window(262_144, false).value(), 8_192);
        assert_eq!(MaxTokens::for_window(1_048_576, true).value(), 16_384);
    }

    #[test]
    fn a_reply_has_a_token_even_in_an_absurd_window() {
        assert_eq!(MaxTokens::for_window(0, false).value(), 1);
        assert_eq!(MaxTokens::for_window(1, true).value(), 1);
    }

    #[test]
    fn the_default_seed_is_random() {
        assert_eq!(Seed::default(), Seed::random());
        assert_eq!(Seed::random().value(), None);
    }

    #[test]
    fn a_fixed_seed_below_u32_max_is_accepted() {
        for value in [0, 42, u32::MAX - 1] {
            assert_eq!(Seed::fixed(value).map(Seed::value), Ok(Some(value)));
        }
    }

    #[test]
    fn a_fixed_seed_of_u32_max_is_rejected() {
        assert_eq!(Seed::fixed(u32::MAX), Err(DomainError::ReservedSeed));
    }

    #[test]
    fn default_params_leave_the_sampling_to_the_model() {
        let params = GenerationParams::default();

        // No temperature nor top_p: the model's own recommendation applies.
        assert_eq!(params.temperature, None);
        assert_eq!(params.top_p, None);
        assert_eq!(params.max_tokens, MaxTokens::default());
        assert_eq!(params.seed, Seed::random());
        assert!(params.thinking);
    }
}
