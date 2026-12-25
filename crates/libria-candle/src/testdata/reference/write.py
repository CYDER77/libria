"""Writes the reference scores the tests of libria-candle compare with.

For each family of models, a tiny network is run by Hugging Face's
transformers, the reference implementation. Its weights are not kept: each
one follows from its name (`value` below, which `reference.rs` repeats), so
that a file holds only a config.json, the names and shapes of the weights,
and the scores.

A developer's tool, never shipped nor run by `just ci`:

    uv venv /tmp/reference && . /tmp/reference/bin/activate
    uv pip install torch --index-url https://download.pytorch.org/whl/cpu
    uv pip install transformers safetensors numpy
    python crates/libria-candle/src/testdata/reference/write.py [family...]
"""

import json
import pathlib
import sys
import tempfile

import numpy as np
import torch
import transformers
from safetensors import safe_open
from safetensors.numpy import save_file

HERE = pathlib.Path(__file__).parent

# Longer than every sliding window and every original context below, so that
# the scores tell whether both are followed.
TOKENS = [place * 7 % 31 + 1 for place in range(41)]

# What the tiny networks share; the names are those of config.json.
SIZES = dict(
    vocab_size=32,
    hidden_size=16,
    intermediate_size=24,
    num_hidden_layers=4,
    num_attention_heads=4,
    num_key_value_heads=2,
    max_position_embeddings=128,
    rms_norm_eps=1e-5,
    bos_token_id=1,
    eos_token_id=2,
    pad_token_id=0,
)
LLAMA3 = dict(
    rope_type="llama3",
    factor=8.0,
    low_freq_factor=1.0,
    high_freq_factor=4.0,
    original_max_position_embeddings=16,
)
YARN = dict(
    rope_type="yarn",
    factor=8.0,
    beta_fast=32.0,
    beta_slow=1.0,
    original_max_position_embeddings=16,
)
MINISTRAL3 = {
    **SIZES,
    "model_type": "ministral3",
    "head_dim": 8,
    "tie_word_embeddings": True,
    "rope_parameters": {
        **YARN,
        "rope_theta": 10000.0,
        "mscale": 1.0,
        "mscale_all_dim": 1.0,
        "llama_4_scaling_beta": 0.1,
    },
}
GEMMA3 = {
    **SIZES,
    "model_type": "gemma3_text",
    "num_hidden_layers": 6,
    "head_dim": 8,
    "query_pre_attn_scalar": 12,
    "sliding_window": 8,
    "sliding_window_pattern": 3,
    "rope_theta": 1000000.0,
    "rope_local_base_freq": 10000.0,
    "rope_scaling": {"rope_type": "linear", "factor": 8.0},
}
QWEN3_5 = {
    **SIZES,
    "head_dim": 8,
    "linear_conv_kernel_dim": 4,
    "linear_key_head_dim": 4,
    "linear_value_head_dim": 4,
    "linear_num_key_heads": 2,
    "linear_num_value_heads": 4,
    "layer_types": ["linear_attention", "full_attention"] * 2,
    "rope_parameters": {
        "rope_type": "default",
        "rope_theta": 10000.0,
        "partial_rotary_factor": 0.5,
        "mrope_section": [1, 1, 0],
        "mrope_interleaved": True,
    },
}
VISION = dict(
    hidden_size=16, intermediate_size=16, num_hidden_layers=1, num_attention_heads=2
)
MOE = dict(num_experts=4, num_experts_per_tok=2, moe_intermediate_size=12)

# The class that runs each family, and its config.json.
FAMILIES = {
    "qwen2": ("Qwen2ForCausalLM", {**SIZES, "model_type": "qwen2"}),
    "qwen3": ("Qwen3ForCausalLM", {**SIZES, "model_type": "qwen3", "head_dim": 8}),
    "qwen3_moe": (
        "Qwen3MoeForCausalLM",
        {**SIZES, **MOE, "model_type": "qwen3_moe", "head_dim": 8, "norm_topk_prob": True,
         "decoder_sparse_step": 1, "mlp_only_layers": [1]},
    ),
    "llama": (
        "LlamaForCausalLM",
        {**SIZES, "model_type": "llama", "rope_theta": 10000.0, "rope_scaling": LLAMA3,
         "tie_word_embeddings": True},
    ),
    "llama-with-biases": (
        "LlamaForCausalLM",
        {**SIZES, "model_type": "llama", "head_dim": 8, "attention_bias": True, "mlp_bias": True,
         "rope_scaling": {"type": "linear", "factor": 2.0}},
    ),
    "mistral": (
        "MistralForCausalLM",
        {**SIZES, "model_type": "mistral", "head_dim": 8, "sliding_window": 8},
    ),
    "ministral3": ("Ministral3ForCausalLM", MINISTRAL3),
    "mistral3": (
        "Mistral3ForConditionalGeneration",
        {"model_type": "mistral3", "text_config": MINISTRAL3,
         "vision_config": {**VISION, "model_type": "pixtral", "image_size": 8, "patch_size": 4,
                           "head_dim": 8}},
    ),
    "mixtral": (
        "MixtralForCausalLM",
        {**SIZES, "model_type": "mixtral", "num_local_experts": 4, "num_experts_per_tok": 2,
         "sliding_window": None},
    ),
    "phi3": (
        "Phi3ForCausalLM",
        {**SIZES, "hidden_size": 32, "model_type": "phi3", "partial_rotary_factor": 0.5,
         "original_max_position_embeddings": 16, "sliding_window": 200,
         "rope_scaling": {"type": "longrope", "short_factor": [1.0, 1.0],
                          "long_factor": [1.5, 3.0]}},
    ),
    "smollm3": (
        "SmolLM3ForCausalLM",
        {**SIZES, "model_type": "smollm3", "no_rope_layers": [1, 1, 1, 0]},
    ),
    "gemma2": (
        "Gemma2ForCausalLM",
        {**SIZES, "model_type": "gemma2", "head_dim": 8, "query_pre_attn_scalar": 12,
         "sliding_window": 8, "attn_logit_softcapping": 5.0, "final_logit_softcapping": 3.0},
    ),
    "gemma3_text": ("Gemma3ForCausalLM", GEMMA3),
    "gemma3": (
        "Gemma3ForConditionalGeneration",
        {"model_type": "gemma3", "text_config": GEMMA3, "mm_tokens_per_image": 4,
         "vision_config": {**VISION, "model_type": "siglip_vision_model", "image_size": 8,
                           "patch_size": 4}},
    ),
    "granite": (
        "GraniteForCausalLM",
        {**SIZES, "model_type": "granite", "embedding_multiplier": 3.0,
         "attention_multiplier": 0.3, "residual_multiplier": 0.4, "logits_scaling": 2.0},
    ),
    "olmo2": ("Olmo2ForCausalLM", {**SIZES, "model_type": "olmo2"}),
    "olmo3": (
        "Olmo3ForCausalLM",
        {**SIZES, "model_type": "olmo3", "sliding_window": 8, "rope_theta": 500000.0,
         "layer_types": ["sliding_attention", "sliding_attention", "sliding_attention",
                         "full_attention"],
         "rope_scaling": {**YARN, "attention_factor": 1.2}},
    ),
    "qwen3_5": (
        "Qwen3_5ForConditionalGeneration",
        {"model_type": "qwen3_5", "tie_word_embeddings": True,
         "text_config": {**QWEN3_5, "model_type": "qwen3_5_text", "tie_word_embeddings": True},
         "vision_config": {"model_type": "qwen3_5", "depth": 1, "hidden_size": 16,
                           "intermediate_size": 16, "num_heads": 2, "out_hidden_size": 16}},
    ),
    "qwen3_5_moe": (
        "Qwen3_5MoeForConditionalGeneration",
        {"model_type": "qwen3_5_moe",
         "text_config": {**QWEN3_5, **MOE, "model_type": "qwen3_5_moe_text",
                         "shared_expert_intermediate_size": 12},
         "vision_config": {"model_type": "qwen3_5_moe", "depth": 1, "hidden_size": 16,
                           "intermediate_size": 16, "num_heads": 2, "out_hidden_size": 16}},
    ),
    "muse_glimmer": (
        "MuseGlimmerForConditionalGeneration",
        {"model_type": "muse_glimmer", "out_hidden_size": 16, "projector_hidden_size": 16,
         "text_config": {**SIZES, "model_type": "muse_glimmer_text", "head_dim": 8,
                         "sliding_window": 8, "qk_scale_factor": 3.87, "post_norm_eps": 1e-8,
                         "output_multiplier": 0.2, "final_logit_softcapping": 3.0,
                         "layer_rope_theta": [10000.0, 10000.0, 10000.0, 0],
                         "layer_types": ["sliding_attention", "sliding_attention",
                                         "sliding_attention", "full_attention"],
                         "rope_parameters": {"rope_type": "default", "rope_theta": 10000.0}},
         "vision_config": {**VISION, "model_type": "muse_glimmer_vision"}},
    ),
}


def value(name: str, shape: list[int]) -> np.ndarray:
    """The weight called `name`: numbers that look drawn at random."""
    seed = 2166136261
    for byte in name.encode():
        seed = (seed ^ byte) * 16777619 % 2**32
    place = np.arange(int(np.prod(shape)), dtype=np.uint64)
    mixed = (seed + place * 2654435761) % 2**32
    mixed ^= mixed >> 16
    mixed = mixed * 0x45D9F3B % 2**32
    mixed ^= mixed >> 16
    spread = mixed.astype(np.float64) / 2**32 - 0.5
    # A norm multiplies what it is given by a number close to one.
    numbers = 1.0 + 0.4 * spread if "norm" in name else 1.6 * spread
    return numbers.astype(np.float32).reshape(shape)


def reference(network: str, config: dict) -> dict:
    """What transformers scores with the `network` that `config` describes."""
    settings = {key: item for key, item in config.items() if key != "model_type"}
    settings = transformers.AutoConfig.for_model(config["model_type"], **settings)
    settings._attn_implementation = "eager"
    build = getattr(transformers, network)
    with tempfile.TemporaryDirectory() as folder:
        # Saved once for the names the hub's files use, which are not
        # always those of transformers' own modules.
        build(settings).save_pretrained(folder)
        path = pathlib.Path(folder) / "model.safetensors"
        with safe_open(path, "np") as file:
            shapes = {name: file.get_slice(name).get_shape() for name in sorted(file.keys())}
        save_file({name: value(name, shape) for name, shape in shapes.items()}, path,
                  metadata={"format": "pt"})
        model, loading = build.from_pretrained(
            folder, dtype=torch.float32, attn_implementation="eager", output_loading_info=True)
        assert not loading["missing_keys"], loading
        assert not loading["unexpected_keys"], loading
    model.eval()
    with torch.no_grad():
        scores = model(torch.tensor([TOKENS])).logits[0]
    # Text alone is run: the weights that read images are left out.
    text = {name: shape for name, shape in shapes.items()
            if not any(part in name for part in ("vision", "visual", "projector", "adapter"))}
    return {
        "transformers": transformers.__version__,
        "config": {"architectures": [network], **config},
        "weights": text,
        "tokens": TOKENS,
        # After all the tokens but the last, then after the last one too.
        "scores": [[round(float(score), 6) for score in scores[place]] for place in (-2, -1)],
    }


def written(content: dict) -> str:
    """`content` as JSON, one weight or list of scores a line."""
    lines = []
    for key, item in content.items():
        if key == "weights":
            rows = ",\n".join(f"    {json.dumps(name)}: {json.dumps(list(shape))}"
                              for name, shape in item.items())
            lines.append(f'  "weights": {{\n{rows}\n  }}')
        else:
            lines.append(f"  {json.dumps(key)}: {json.dumps(item)}")
    return "{\n" + ",\n".join(lines) + "\n}\n"


for family in sys.argv[1:] or FAMILIES:
    network, config = FAMILIES[family]
    (HERE / f"{family}.json").write_text(written(reference(network, config)))
    print(family)
