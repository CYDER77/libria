# llama-server spike (throwaway)

Evidence for [ADR 0002](../docs/adr/0002-gguf-engine-llama-server.md).
Nothing here is merged. `llama-server` is a standalone Cargo package, kept
out of the LibrIA workspace by an empty `[workspace]` table, with its own
`Cargo.lock`. It uses `std::process` and a blocking HTTP client (`ureq` 3,
no TLS), as an adapter would.

| File | What it does |
|------|--------------|
| `src/server.rs` | Starts `llama-server` on 127.0.0.1 and a free port, the API key in `LLAMA_API_KEY`, `--no-webui`; waits for `GET /health`; stops it with SIGTERM; reads its memory from `/proc`; optional `PR_SET_PDEATHSIG`. |
| `src/sse.rs` | Reads a streamed `/v1/chat/completions` answer and sums it up. |
| `src/experiments.rs` | One function per question (below). |
| `run-cuda.sh` | The same on an NVIDIA machine, with the official CUDA 13.5 build. Not run: the spike's machine has no NVIDIA GPU. |

## Reproduce

The engine: llama.cpp release v1.2.0, build `b13368` (commit `7b923e60a`),
the official archives from <https://github.com/ggml-org/llama.cpp/releases/tag/b13368>,
each in a folder of its own:

| Archive | SHA-256 |
|---------|---------|
| `llama-b13368-bin-ubuntu-x64.tar.gz` (CPU) | `20bc773e5520fd593df1cd7f51d9845f4b7e565296fbda940db739727358ba83` |
| `llama-b13368-bin-ubuntu-vulkan-x64.tar.gz` | `cf3808175fe69d93f2b5283a9585638603cb61a7b4e6bb7e03fc2f8994ebddd5` |
| `llama-b13368-bin-ubuntu-cuda-13.5-x64.tar.gz` | `5e02a5c20816617e12a1a80bccb28adb796effd60a277280bedece458d7f3ebd` |
| `cudart-llama-b13368-bin-ubuntu-cuda-13.5-x64.tar.gz` | `23b3f4a151e762dc15690450a4504b6d0e32cce441a6b6fbe9ae9c5cb3cb875d` |
| `llama-b13368-bin-win-cpu-x64.zip` (inspected only) | `6ddc1b22f4d41c191097cb1474e6ccc64d76f006c2b178cb04c61e64cddc103f` |
| `llama-b13368-bin-win-vulkan-x64.zip` (inspected only) | `77549767d85ad0fa04d8c5823394baad7b24ee032e2f444b065c65d51e125a07` |

```sh
cd spikes/llama-server && cargo build --release
SPIKE=./target/release/llama-server-spike
CPU=<folder>/llama-b13368        # unpacked CPU archive
VK=<folder>/llama-b13368         # unpacked Vulkan archive
SMALL=~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf
QWEN38=<models-dev>/unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ1_S.gguf

# Arguments after `--` go to llama-server. Logs go to $SPIKE_LOGS (./logs).
$SPIKE info $CPU $SMALL                       # start, key, --fit, sampling, memory, stop
$SPIKE info $CPU $SMALL -- -c 4096 -np 1
$SPIKE info $VK $SMALL -- -lv 4               # -lv 4 logs what --fit decided
$SPIKE stream $CPU $SMALL "Write a haiku about the sea." - 128 -- -c 4096 -np 1
$SPIKE stream $VK $QWEN38 "What is 17 times 23?" - 60 -- -c 8192 -np 1
$SPIKE stream $VK $QWEN38 "What is 17 times 23?" - 60 none -- -c 8192 -np 1
SPIKE_EXTRA='{"reasoning_effort":"none"}' $SPIKE stream $VK <model> "<prompt>" - 300 -- -c 8192 -np 1
$SPIKE cancel $CPU $SMALL -- -c 4096 -np 1    # close the stream after 20 chunks
$SPIKE control $VK $QWEN38 40 -- -c 8192 -np 1  # reasoning_end after 40 chunks
$SPIKE cache $CPU $SMALL 6 -- -c 16384 -np 1    # turns of a 3,350-token conversation
SPIKE_KWARGS='{"enable_thinking": false}' $SPIKE cache $VK $QWEN38 6 -- -c 16384 -np 1
$SPIKE orphan $CPU $SMALL plain -- -c 4096 -np 1   # also: pdeathsig, pdeathsig-thread
$SPIKE port0 $VK $SMALL -- -lv 4              # --port 0: the port is in the log
$SPIKE models $VK <file.gguf>...              # load, answer, thinking off, sampling
# No network at all, loopback only:
unshare -rn sh -c 'ip link set lo up; $SPIKE info $CPU $SMALL -- -c 4096 -np 1'
# A split model, from the small one:
$CPU/llama-gguf-split --split --split-max-size 150M $SMALL <dir>/qwen2.5-0.5b-q4km
```

Models: the GGUF files of `models-dev/` (Qwen3.8-27B `UD-IQ1_S`,
Inkling-2-Mini `UD-IQ1_S` and `UD-IQ1_M`), plus files found elsewhere on
the machine (`gemma4-coding-Q2_K.gguf`, gpt-oss-20b `MXFP4` and its
eagle3 draft head, LFM3-Omni-2B `BF16`, Phi-3.5-mini `Q4_K_M`) and
`unsloth/gemma-4-E2B-it-GGUF`'s `gemma-4-E2B-it-Q4_K_M.gguf` (sha256
`740185b2…1e4ec34b8`, Apache-2.0), downloaded for the spike since no sound
Gemma 4 file was at hand.

`cargo deny --config ../../deny.toml check` passes but for
"license-not-encountered" errors, as in the safetensors spike: the allow
list is the workspace's.
