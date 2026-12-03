# Safetensors engine spike (throwaway)

Evidence for [ADR 0001](../docs/adr/0001-safetensors-engine.md). Nothing
here is merged: each folder is a standalone Cargo package, kept out of the
LibrIA workspace by an empty `[workspace]` table, with its own `Cargo.lock`.

| Folder | What it is |
|--------|------------|
| `candle-chat` | Loads Qwen2.5 safetensors with candle 0.11.1, renders the chat template with minijinja, streams a reply from a worker thread. `LORA=<dir>` merges a PEFT adapter at load time. |
| `mistralrs-chat` | Same with mistral.rs 0.8.1 (the last version on crates.io), through its blocking API. `ISQ=Q4K` quantizes at load, `LORA=<hub id>` loads an adapter. |
| `mistralrs-git` | Not built: lets `cargo deny` check the graph of mistral.rs v0.9.5, which is only on GitHub. |
| `llama-baseline` | Reference point: the same model as GGUF Q4_K_M through LibrIA's own `LlamaEngine`. |

## Reproduce

The model: `Qwen/Qwen2.5-0.5B-Instruct` (config.json, generation_config.json,
tokenizer.json, tokenizer_config.json, model.safetensors, sha256
`fdf756fa…288fb7fe`), downloaded to `~/models/Qwen2.5-0.5B-Instruct`.

```sh
cd spikes/candle-chat && cargo build --release
RAYON_NUM_THREADS=12 ./target/release/candle-chat ~/models/Qwen2.5-0.5B-Instruct f16
STOP_AFTER=5 ./target/release/candle-chat ~/models/Qwen2.5-0.5B-Instruct f32   # cancellation

cd spikes/mistralrs-chat && cargo build --release
# `unshare -rn` runs it without network access, to prove nothing goes online.
RAYON_NUM_THREADS=12 unshare -rn ./target/release/mistralrs-chat ~/models/Qwen2.5-0.5B-Instruct auto
ISQ=Q4K unshare -rn ./target/release/mistralrs-chat ~/models/Qwen2.5-0.5B-Instruct auto
STOP_AFTER=5 unshare -rn ./target/release/mistralrs-chat ~/models/Qwen2.5-0.5B-Instruct auto

# cargo deny with LibrIA's own rules, from any spike folder. Expect
# "license-not-encountered" errors: the allow list is the workspace's, and
# a spike's smaller graph does not use every licence on it.
cargo deny --config ../../deny.toml check
```

LoRA adapter used: `mavrii-dev/qwen2.5-0.5b-instruct-python-lora`
(`adapter_config.json`, `adapter_model.safetensors`). mistral.rs 0.8.1 only
takes a hub id, so the adapter was laid out as a Hugging Face cache
(`$HF_HUB_CACHE/models--local--python-lora/refs/main` holding `local`, the
two files in `snapshots/local/`) and loaded as `LORA=local/python-lora`.

CUDA builds were compiled, not run (no NVIDIA GPU here), against CUDA
toolkits installed from NVIDIA's pip wheels in a scratch folder
(`nvidia-cuda-nvcc`, `-runtime`, `-nvrtc`, `-crt`, `-cccl`, `nvidia-cublas`,
`nvidia-curand`, `nvidia-nvvm`), with `CUDA_ROOT`, `PATH`,
`CUDARC_CUDA_VERSION` (13040 or 13020) and `CUDA_COMPUTE_CAP=89` set, into
`target-cuda`: `cargo build --release --features cuda`.
