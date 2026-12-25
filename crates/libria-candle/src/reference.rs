//! Compares each family of models with transformers, Hugging Face's
//! reference implementation, on tiny networks: `testdata/reference` holds
//! what it scored, and `write.py`, beside, how to write it again.

use std::collections::BTreeMap;

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use serde::Deserialize;

use crate::architecture::Architecture;
use crate::network::Model;

/// Every reference, by the name of its file.
const REFERENCES: &[(&str, &str)] = &[
    ("qwen2", include_str!("testdata/reference/qwen2.json")),
    ("qwen3", include_str!("testdata/reference/qwen3.json")),
    (
        "qwen3_moe",
        include_str!("testdata/reference/qwen3_moe.json"),
    ),
    ("qwen3_5", include_str!("testdata/reference/qwen3_5.json")),
    (
        "qwen3_5_moe",
        include_str!("testdata/reference/qwen3_5_moe.json"),
    ),
    ("llama", include_str!("testdata/reference/llama.json")),
    (
        "llama-with-biases",
        include_str!("testdata/reference/llama-with-biases.json"),
    ),
    ("mistral", include_str!("testdata/reference/mistral.json")),
    (
        "ministral3",
        include_str!("testdata/reference/ministral3.json"),
    ),
    ("mistral3", include_str!("testdata/reference/mistral3.json")),
    ("mixtral", include_str!("testdata/reference/mixtral.json")),
    ("phi3", include_str!("testdata/reference/phi3.json")),
    ("smollm3", include_str!("testdata/reference/smollm3.json")),
    ("gemma2", include_str!("testdata/reference/gemma2.json")),
    (
        "gemma3_text",
        include_str!("testdata/reference/gemma3_text.json"),
    ),
    ("gemma3", include_str!("testdata/reference/gemma3.json")),
    ("granite", include_str!("testdata/reference/granite.json")),
    ("olmo2", include_str!("testdata/reference/olmo2.json")),
    ("olmo3", include_str!("testdata/reference/olmo3.json")),
    (
        "muse_glimmer",
        include_str!("testdata/reference/muse_glimmer.json"),
    ),
];

/// The window the networks open: longer than the lengths their places are
/// stretched from.
const WINDOW: u32 = 128;

/// What transformers scored with one tiny network.
#[derive(Deserialize)]
struct Reference {
    config: serde_json::Value,
    /// The shape of each weight, by its name.
    weights: BTreeMap<String, Vec<usize>>,
    tokens: Vec<u32>,
    /// The scores after every token but the last, then after them all.
    scores: [Vec<f32>; 2],
}

impl Reference {
    fn read(text: &str) -> Self {
        serde_json::from_str(text).unwrap()
    }

    fn weights(&self) -> BTreeMap<String, Tensor> {
        let tensor = |(name, shape): (&String, &Vec<usize>)| {
            let numbers = numbers(name, shape.iter().product());
            let weight = Tensor::from_vec(numbers, shape.as_slice(), &Device::Cpu).unwrap();
            (name.clone(), weight)
        };
        self.weights.iter().map(tensor).collect()
    }

    fn network(&self, dtype: DType) -> Model {
        self.network_of(self.weights(), dtype)
    }

    fn network_of(&self, weights: BTreeMap<String, Tensor>, dtype: DType) -> Model {
        let weights = weights
            .into_iter()
            .map(|(name, weight)| (name, weight.to_dtype(dtype).unwrap()))
            .collect();
        Architecture::from_config(&self.config.to_string())
            .unwrap()
            .build(
                &VarBuilder::from_tensors(weights, dtype, &Device::Cpu),
                WINDOW,
            )
            .unwrap()
    }
}

/// The numbers of the weight called `name`, as `value` in `write.py` makes
/// them.
fn numbers(name: &str, count: usize) -> Vec<f32> {
    let seed = name.bytes().fold(2_166_136_261_u32, |seed, byte| {
        (seed ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    let is_norm = name.contains("norm");
    (0..count)
        .map(|place| {
            let mut mixed = seed.wrapping_add((place as u32).wrapping_mul(2_654_435_761));
            mixed ^= mixed >> 16;
            mixed = mixed.wrapping_mul(0x45D_9F3B);
            mixed ^= mixed >> 16;
            let spread = f64::from(mixed) / 4_294_967_296.0 - 0.5;
            (if is_norm {
                1.0 + 0.4 * spread
            } else {
                1.6 * spread
            }) as f32
        })
        .collect()
}

/// The scores after `tokens`, the first at `position`.
fn scores(network: &mut Model, tokens: &[u32], position: usize) -> Vec<f32> {
    network
        .next_token_scores(tokens, position, &Device::Cpu)
        .and_then(|scores| scores.to_dtype(DType::F32)?.to_vec1())
        .unwrap()
}

/// The largest difference between two lists of scores.
fn gap(scores: &[f32], expected: &[f32]) -> f32 {
    assert_eq!(scores.len(), expected.len());
    let differences = scores.iter().zip(expected).map(|(a, b)| (a - b).abs());
    // A NaN is no small difference: `max` alone would leave it out.
    differences.fold(0.0, |largest, one| {
        if one.is_nan() {
            f32::INFINITY
        } else {
            one.max(largest)
        }
    })
}

/// Runs `check` on every reference, and names those it finds wrong.
fn every_family(check: impl Fn(&Reference) -> Result<(), String>) {
    let wrong: Vec<String> = REFERENCES
        .iter()
        .filter_map(|(name, text)| {
            let reference = Reference::read(text);
            let model_type = reference.config["model_type"].as_str().unwrap();
            if Architecture::from_config(&reference.config.to_string()).is_err() {
                return Some(format!("{name}: {model_type} is not run"));
            }
            check(&reference).err().map(|why| format!("{name}: {why}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn near(what: &str, scores: &[f32], expected: &[f32], tolerance: f32) -> Result<(), String> {
    let gap = gap(scores, expected);
    if gap < tolerance {
        Ok(())
    } else {
        Err(format!("{gap} apart {what}"))
    }
}

#[test]
fn every_family_gives_the_scores_of_transformers() {
    every_family(|reference| {
        let mut network = reference.network(DType::F32);
        let (last, before) = reference.tokens.split_last().unwrap();

        // A conversation, then one token after it, as a reply is written.
        let after_all_but_one = scores(&mut network, before, 0);
        let after_all = scores(&mut network, &[*last], before.len());

        near(
            "on a conversation",
            &after_all_but_one,
            &reference.scores[0],
            1e-3,
        )?;
        near(
            "on the token after it",
            &after_all,
            &reference.scores[1],
            1e-3,
        )
    });
}

#[test]
fn a_conversation_read_in_blocks_gives_the_scores_of_one_read_at_once() {
    every_family(|reference| {
        let loaded = Architecture::from_config(&reference.config.to_string())
            .unwrap()
            .dtype();
        for (dtype, tolerance) in [(DType::F32, 1e-3), (loaded, 2e-1)] {
            let mut network = reference.network(dtype);
            let mut in_blocks = Vec::new();
            for (block, position) in reference.tokens.chunks(7).zip((0..).step_by(7)) {
                in_blocks = scores(&mut network, block, position);
            }
            near(
                &format!("in {dtype:?}"),
                &in_blocks,
                &reference.scores[1],
                tolerance,
            )?;
        }
        Ok(())
    });
}

#[test]
fn a_network_forgets_a_conversation_whole() {
    every_family(|reference| {
        let mut network = reference.network(DType::F32);
        scores(&mut network, &[3, 1, 4, 1, 5], 0);
        network.forget();

        let anew = scores(&mut network, &reference.tokens, 0);

        near(
            "after another conversation",
            &anew,
            &reference.scores[1],
            1e-3,
        )
    });
}
