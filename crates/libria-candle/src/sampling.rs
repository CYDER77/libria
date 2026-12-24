use std::hash::{BuildHasher, RandomState};

use candle_transformers::generation::{LogitsProcessor, Sampling};
use libria_domain::{GenerationParams, Seed};

use crate::recommended::Recommended;

/// Picks each next token the way the settings ask: keep the likeliest
/// tokens, up to a count (`top_k`) then to a share of probability (`top_p`),
/// sharpen or flatten their scores by the temperature, then draw one at
/// random. At temperature 0 the likeliest token is always picked, without a
/// draw.
///
/// What the user chose, in `params`, comes first, then what the model
/// `recommends`, then the domain's default.
pub(crate) fn sampler(params: GenerationParams, recommends: &Recommended) -> LogitsProcessor {
    let temperature = params.temperature.or(recommends.temperature);
    let temperature = f64::from(temperature.unwrap_or_default().value());
    let p = f64::from(
        params
            .top_p
            .or(recommends.top_p)
            .unwrap_or_default()
            .value(),
    );
    let sampling = match recommends.top_k {
        _ if temperature <= 0.0 => Sampling::ArgMax,
        None => Sampling::TopP { p, temperature },
        Some(k) => Sampling::TopKThenTopP {
            k: usize::from(k),
            p,
            temperature,
        },
    };
    LogitsProcessor::from_sampling(seed(params.seed), sampling)
}

/// The seed of the sampler's random draws: the one asked for, or a new
/// random one.
fn seed(seed: Seed) -> u64 {
    match seed.value() {
        Some(seed) => u64::from(seed),
        // The standard library's hasher is keyed at random, a new key each
        // time, so the hash of anything is a random number: no need for a
        // crate of random numbers for one seed per reply.
        None => RandomState::new().hash_one(()),
    }
}

#[cfg(test)]
mod tests {
    use candle_core::{Device, Tensor};
    use libria_domain::{Temperature, TopP};

    use super::*;

    fn scores(values: &[f32]) -> Tensor {
        Tensor::new(values, &Device::Cpu).unwrap()
    }

    #[test]
    fn at_temperature_zero_the_likeliest_token_is_always_picked() {
        let params = GenerationParams {
            temperature: Some(Temperature::new(0.0).unwrap()),
            seed: Seed::random(),
            ..GenerationParams::default()
        };
        let mut sampler = sampler(params, &Recommended::default());

        for _ in 0..20 {
            assert_eq!(sampler.sample(&scores(&[0.1, 3.0, 2.9])).unwrap(), 1);
        }
    }

    /// The tokens a sampler picks in `draws` draws from `values`.
    fn picks(params: GenerationParams, values: &[f32], draws: usize) -> Vec<u32> {
        let mut sampler = sampler(params, &Recommended::default());
        let mut picked: Vec<u32> = (0..draws)
            .map(|_| sampler.sample(&scores(values)).unwrap())
            .collect();
        picked.sort_unstable();
        picked.dedup();
        picked
    }

    #[test]
    fn above_temperature_zero_tokens_are_drawn_among_the_likeliest_up_to_top_p() {
        // Two tokens of 47 % each, then one of 6 %: the first two reach
        // top_p, so only they are drawn, each in turn.
        let params = GenerationParams {
            temperature: Some(Temperature::new(1.0).unwrap()),
            top_p: Some(TopP::new(0.5).unwrap()),
            seed: Seed::fixed(7).unwrap(),
            ..GenerationParams::default()
        };

        assert_eq!(picks(params, &[2.0, 2.0, 0.0], 100), [0, 1]);
    }

    #[test]
    fn settings_left_out_take_the_domain_s_defaults() {
        let seed = Seed::fixed(7).unwrap();
        let left_out = GenerationParams {
            seed,
            ..GenerationParams::default()
        };
        let spelled_out = GenerationParams {
            temperature: Some(Temperature::default()),
            top_p: Some(TopP::default()),
            ..left_out
        };
        let values = [2.0, 1.5, 1.0, 0.5];
        let draws = |params| {
            let mut sampler = sampler(params, &Recommended::default());
            (0..50)
                .map(|_| sampler.sample(&scores(&values)).unwrap())
                .collect::<Vec<u32>>()
        };

        assert_eq!(draws(left_out), draws(spelled_out));
    }

    /// The tokens picked in 100 draws among four, each a little likelier
    /// than the next, when the user chose `params`.
    fn picks_with(params: GenerationParams, recommended: Recommended) -> Vec<u32> {
        let params = GenerationParams {
            seed: Seed::fixed(7).unwrap(),
            ..params
        };
        let mut sampler = sampler(params, &recommended);
        let mut picked: Vec<u32> = (0..100)
            .map(|_| sampler.sample(&scores(&[1.3, 1.2, 1.1, 1.0])).unwrap())
            .collect();
        picked.sort_unstable();
        picked.dedup();
        picked
    }

    #[test]
    fn what_the_model_recommends_is_used_when_the_user_chose_nothing() {
        let chose_nothing = GenerationParams::default();
        let recommending = |temperature: Option<f32>, top_k, top_p: Option<f32>| {
            let recommended = Recommended {
                temperature: temperature.map(|value| Temperature::new(value).unwrap()),
                top_k,
                top_p: top_p.map(|value| TopP::new(value).unwrap()),
            };
            picks_with(chose_nothing, recommended)
        };

        assert_eq!(recommending(None, None, None), [0, 1, 2, 3]);
        assert_eq!(recommending(Some(0.0), None, None), [0]);
        assert_eq!(recommending(None, Some(3), None), [0, 1, 2]);
        assert_eq!(recommending(None, None, Some(0.4)), [0, 1]);
        assert_eq!(recommending(None, Some(3), Some(0.4)), [0, 1]);
        assert_eq!(recommending(Some(0.0), Some(3), None), [0]);
    }

    #[test]
    fn what_the_user_chose_comes_before_what_the_model_recommends() {
        let recommended = Recommended {
            temperature: Some(Temperature::new(0.0).unwrap()),
            top_k: None,
            top_p: Some(TopP::new(0.1).unwrap()),
        };
        let chosen = GenerationParams {
            temperature: Some(Temperature::new(1.0).unwrap()),
            top_p: Some(TopP::new(1.0).unwrap()),
            ..GenerationParams::default()
        };

        assert_eq!(picks_with(chosen, recommended), [0, 1, 2, 3]);
    }

    #[test]
    fn a_fixed_seed_is_used_as_is() {
        assert_eq!(seed(Seed::fixed(42).unwrap()), 42);
    }

    #[test]
    fn a_random_seed_differs_each_time() {
        assert_ne!(seed(Seed::random()), seed(Seed::random()));
    }
}
