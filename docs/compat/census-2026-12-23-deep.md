# Compatibility census, 2026-12-23

How many of the hub's most downloaded models LibrIA can run, judged by the
verdict the app uses (`libria_domain::judge`) from the facts the hub gives,
then, for GGUF, from the header of each repository's best file. Written by
`just census --deep`; the table of every repository is [census-2026-12-23-deep.csv](census-2026-12-23-deep.csv).

- Commit: b5ce739, with changes not committed
- Engines:
  - GGUF: llama.cpp b13368 (llama-server), 153 chat architectures, 35 known as no chat model's, 37 tensor types
  - safetensors: candle 0.11.1, 1 chat architectures, 0 known as no chat model's, 11 tensor types
- Memory: 62.1 GiB, the memory of the machine that ran the census
- Lists: the 200 most downloaded GGUF repositories and the 200 most downloaded safetensors repositories, as Discover lists them, then the watch list (compat/watchlist.toml), apart.

## Verdicts

| Verdict | GGUF | safetensors | Both lists |
|---|---|---|---|
| Usable | 17 (8.5 %) | 17 (8.5 %) | 34 (8.5 %) |
| Usable with warnings | 133 (66.5 %) | 3 (1.5 %) | 136 (34.0 %) |
| Unusable | 50 (25.0 %) | 180 (90.0 %) | 230 (57.5 %) |
| Not judged | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Total | 200 | 200 | 400 |

## What the headers changed

In the GGUF list, each repository judged by the header of its best file, against
the verdict the hub's facts alone give that file.

Headers read: 178. Too long to read: 0. Not asked for: 22.
Verdicts changed: 29.

| Repository | File | From the hub's facts | From the header |
|---|---|---|---|
| AtomicChat/Qwen4-35B-A3B-Uncensored-GGUF | recompute-20261205/gguf/Qwen4-35B-A3B-Uncensored-AD-Q4_K_M.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model |
| ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF | ngram/Qwen4-35B-A3B-ngram-BF16.gguf | Not judged: architecture, chat template | Unusable: missing files |
| agentionai/Qwen3.8-Flash-Next-Gyro-GGUF | Qwen3.8-Flash-Next-PLE-IQ4_NL-GyroS.gguf | Usable with warnings: reasoning model | Unusable: companion file |
| prism-ml/Ternary-Bonsai-2-9B-gguf | Ternary-Bonsai-2-9B-PQ2_0-MTP-Q8_0.gguf | Not judged: architecture, chat template | Unusable: unknown tensor type (142) |
| peasantsmith/GLM-5.3-Flash-Maya-GGUF | vision/GLM-5.3-Flash-vocab.gguf | Not judged: architecture, tensor types, chat template | Unusable: companion file |
| peculiar-ragdoll/Tiel-Coder-35B-A3B-GGUF-MTP | Tiel-Coder-35B-A3B-MTP-UD-Q8_K_XL.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model |
| huihui-ai/Huihui-Qwen4-35B-A3B-abliterated-GGUF | patch-unsloth/patch-unsloth-all/Huihui-Qwen4-35B-A3B-patch-all-2.gguf | Not judged: architecture, tensor types, chat template | Unusable: not a chat model ((none named)) |
| strata-engine/Qwen4-35B-A3B-Strata | Qwen4-35B-A3B-PLE-Q4.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| cdiamond/Qwen3.8-27B-iMatrix-NVFP4-MTP-GGUF | Qwen3.8-27B-iMatrix-NVFP4-MTP.gguf | Not judged: architecture, tensor types, chat template | Usable with warnings: reasoning model |
| DeepBeepMeep/MiniMax-H3 | Qwen3-VL-32B-Instruct/qwen3vl-32B-MiniMax-H3-Q2_K.gguf | Unusable: no chat template | Unusable: companion file |
| ISTA-DASLab/DeepSeek-V4.1-Flash-1017-GSQ-RCO-GGUF | DeepSeek-V4.1-Flash-Engram-IQ4_NL.gguf | Unusable: too large for this machine | Unusable: missing files |
| huihui-ai/Huihui-Qwen3.8-Flash-Next-abliterated-v2-GGUF | patch-unsloth/patch-unsloth-all/Huihui-Qwen3.8-Flash-Next-abliterated-patch-all.gguf | Not judged: architecture, tensor types, chat template | Unusable: not a chat model ((none named)) |
| DeepBeepMeep/Wan2.1 | Qwen3_8_Flash_Next/Qwen3.8-Flash-Next-vision-BF16.gguf | Unusable: no chat template | Unusable: companion file |
| Jackrong/Qwopus3.8-27B-Flash-V2-GGUF | Qwopus3.8-27B-Flash-V2-MTP-Q8_0.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model |
| agentionai/Qwen3.8-Flash-Next-Gyro-abliterated-Huihui-GGUF | Qwen3.8-Flash-Next-Gyro-M-abliterated-TQ2_0-noPLE.gguf | Usable with warnings: coarse quantization, reasoning model | Unusable: unknown tensor type (144) |
| Maximilian228/Qwen3.8-Flash-Next-NVFP4-GPTQ-Strata | token-embd-bf16.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| SC117/Qwen4-35B-A3B-abliterated-Strata | Qwen4-35B-A3B-PLE-Q4.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| Serveurperso/ACE-Step-1.5-GGUF | acestep-5Hz-lm-0.6B-Q8_0.gguf | Unusable: unknown architecture (acestep-lm) | Unusable: companion file |
| Maximilian228/Qwen3.8-Flash-Next-NVIDIA-NVFP4-Strata | token-embd-bf16.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| DeepBeepMeep/LTX-2 | ltx-2.3-22b-distilled-Q4_K_M_light.gguf | Unusable: unknown architecture (ltxv) | Unusable: companion file |
| prism-ml/Ternary-Bonsai-2-4B-gguf | Ternary-Bonsai-2-4B-PQ2_0-MTP-Q8_0.gguf | Not judged: architecture, chat template | Unusable: unknown tensor type (142) |
| Serveurperso/YuE2-GGUF | SheetSage2-Q8_0.gguf | Unusable: unknown architecture (mert2) | Unusable: companion file |
| Kujirachan/Underdog-Saluki-27B-1.0-MTP-Abliterated-GGUF | Underdog-Saluki-27B-1.0-IQ2-mix-MTP-abliterated.gguf | Not judged: tensor types | Usable with warnings: reasoning model |
| mudler/Ornith-1.5-35B-A3B-APEX-MTP-GGUF | Ornith-1.5-35B-A3B-APEX-MTP-I-Balanced.gguf | Not judged: architecture, tensor types, chat template | Usable with warnings: reasoning model |
| antirez/deepseek-v4.1-flash-gguf | DeepSeek-V4.1-Flash-1017-Vision.gguf | Unusable: unknown architecture (deepseek4-vision) | Unusable: companion file |
| ggml-org/models-moved | tinyllamas/stories260K-be.gguf | Unusable: no chat template | Unusable: damaged file |
| LoyalAI/Underdog-Saluki-27B-1.0 | Underdog-Saluki-27B-1.0-IQ2-mix.gguf | Not judged: tensor types | Usable with warnings: reasoning model |
| cyjin-yl/Qwen3.8-27B-Uncensored-Cyber-agentic-imatrix-GGUF | Qwen3.8-27B-Uncensored-Cyber-IQ4_XS-imatrix-fromq8-plus-mtp.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model |
| mudler/Ornith-1.5-35B-A3B-APEX-GGUF | Ornith-1.5-35B-A3B-APEX-I-Balanced.gguf | Not judged: tensor types | Usable with warnings: reasoning model |

## Reasons

Why the unusable repositories are: the first reason checked, in this order.

| Reason | GGUF | safetensors | Both lists |
|---|---|---|---|
| Companion file | 14 (7.0 %) | 0 (0.0 %) | 14 (3.5 %) |
| Split model | 18 (9.0 %) | 0 (0.0 %) | 18 (4.5 %) |
| Missing files | 3 (1.5 %) | 29 (14.5 %) | 32 (8.0 %) |
| Damaged file | 1 (0.5 %) | 0 (0.0 %) | 1 (0.2 %) |
| Not a chat model | 5 (2.5 %) | 0 (0.0 %) | 5 (1.2 %) |
| Unknown architecture | 0 (0.0 %) | 128 (64.0 %) | 128 (32.0 %) |
| Safetensors quantization not supported | 0 (0.0 %) | 8 (4.0 %) | 8 (2.0 %) |
| Unknown tensor type | 3 (1.5 %) | 0 (0.0 %) | 3 (0.8 %) |
| No chat template | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Chat template not supported | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Gated repository | 1 (0.5 %) | 15 (7.5 %) | 16 (4.0 %) |
| Too large for this machine | 5 (2.5 %) | 0 (0.0 %) | 5 (1.2 %) |

## Warnings

What the usable repositories come with.

| Warning | GGUF | safetensors | Both lists |
|---|---|---|---|
| Coarse quantization | 2 (1.0 %) | 0 (0.0 %) | 2 (0.5 %) |
| Reasoning model | 133 (66.5 %) | 1 (0.5 %) | 134 (33.5 %) |
| Tight memory | 1 (0.5 %) | 2 (1.0 %) | 3 (0.8 %) |

## Facts not known

What the repositories not judged lack.

| Fact | GGUF | safetensors | Both lists |
|---|---|---|---|
| Files | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Architecture | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Tensor types | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Chat template | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |

## Architectures no engine runs

The 20 that make the most repositories unusable, most often first.

| Architecture | Format | Repositories |
|---|---|---|
| qwen3 | safetensors | 22 |
| llama | safetensors | 18 |
| qwen3_5_moe | safetensors | 15 |
| qwen3_5 | safetensors | 12 |
| nemotron_h | safetensors | 9 |
| qwen3_moe | safetensors | 7 |
| gpt_neox | safetensors | 4 |
| mistral | safetensors | 4 |
| phi3 | safetensors | 4 |
| qwen3_next | safetensors | 4 |
| gemma4 | safetensors | 3 |
| gpt2 | safetensors | 3 |
| bloom | safetensors | 2 |
| deepseek_v4 | safetensors | 2 |
| glm4_moe | safetensors | 2 |
| glm_moe_dsa | safetensors | 2 |
| nemotron_labs_diffusion | safetensors | 2 |
| bailing_hybrid | safetensors | 1 |
| exaone | safetensors | 1 |
| gemma2 | safetensors | 1 |

## Watch list

| Repository | Format | Verdict | Best file | Why watched |
|---|---|---|---|---|
| unsloth/Qwen3.8-27B-GGUF | GGUF | Usable with warnings: reasoning model | Qwen3.8-27B-UD-Q8_K_XL.gguf | Diagnosis points 4 and 5: a reasoning model; its 1-bit file answers nothing, its 2-bit one answers well. |
| ornith-ai/Ornith-1.5-9B-GGUF | GGUF | Usable with warnings: reasoning model | Ornith-1.5-9B-BF16.gguf | Diagnosis: not a failure, a reasoning model of the same family that should load. |
| unsloth/Inkling-2-Mini-GGUF | GGUF | Usable with warnings: reasoning model | Inkling-2-Mini-UD-Q8_K_XL.gguf | Diagnosis point 2: an architecture the bundled llama.cpp does not know, a template its built-in engine does not know. |
| unsloth/MiniMax-H3-GGUF | GGUF | Unusable: not a chat model ((none named)) | minimax_h3_fl2va_pruned-Q8_0.gguf | Diagnosis point 3: a video and audio model for stable-diffusion.cpp, in GGUF files without metadata. |
| unsloth/MiniMax-H3-GGUF | safetensors | Unusable: missing files | vae/minimax_h3_audio_vae_fp32.safetensors | Diagnosis point 3: a video and audio model for stable-diffusion.cpp, in GGUF files without metadata. |
| unsloth/Qwen3.8-Flash-Next-GGUF | GGUF | Unusable: split model | UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00003.gguf | Diagnosis points 1 and 6: every quantization split, 67 GB at the smallest; its vision projector looked like the model. |
| ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-GGUF | GGUF | Unusable: split model | Q2_0/Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00002.gguf | Diagnosis point 1: every quantization split, only the vision projector offered. |
| SC117/Qwen3.8-Flash-Next-GSQ-RCO-abliterated-GGUF | GGUF | Unusable: split model | Q2_0/Qwen3.8-Flash-Next-GSQ-RCO-abliterated-Q2_0-00001-of-00002.gguf | Diagnosis point 1: every quantization split, only the vision projector offered. |
| DavidAU/Qwen3.8-Flash-Next-Turbo-Brilliance-50x-Reasoning-Instruct-GSQ-RCO-GGUF | GGUF | Unusable: split model | Unsloth-Swap/Qwen3.8-Flash-Next-BF16-00001-of-00008.gguf | Diagnosis point 1: every quantization split, only the vision projector offered. |
| agentionai/Qwen3.8-Flash-Next-Gyro-GGUF | GGUF | Unusable: companion file | Qwen3.8-Flash-Next-PLE-IQ4_NL-GyroS.gguf | Diagnosis point 6: tensor types no llama.cpp knows, and files without the per-layer embedding table. |
| Qwen/Qwen2.5-0.5B-Instruct | safetensors | Usable | model.safetensors | The safetensors test model (LIBRIA_TEST_SAFETENSORS_MODEL): should be usable. |

## Method

- Lists: Discover's own searches, through libria-hub's catalogue: GGUF
  repositories filed under writing text or under no task, safetensors ones
  filed under text generation, most downloaded first. A repository in both
  lists is judged in each format.
- Facts: the hub's API (each repository's files and their sizes, its details:
  `gguf`, `config`, `safetensors`, `gated`), and one header per GGUF repository:
  the first megabytes of its best file, as the app reads them before a download
  the hub says too little of, and during every one. No header is read for a
  gated repository, a split model or a companion, already refused.
- What the hub answered is kept in compat/cache: `just census --offline` judges
  the same facts again after a change of the code.
- Gated repositories: the hub hides the checksums of their large files
  from whoever has not been granted access, as LibrIA has not, and the
  catalogue leaves out a file without its checksum. A gated repository
  without a model file is counted as gated, not as missing files.
- Each repository is judged by its best file (`Judgement::best`, on the hub's
  facts): usable, then the fewest warnings, then not judged, then the reason
  checked last.
- GGUF: the hub sums up one file of a repository (`gguf`: architecture,
  chat template), found by its size. Its facts are taken for every model
  file of the repository, unless it is a companion (a vision projector,
  architecture `clip`, or a prediction head): then they are not known. The
  hub gives no GGUF file's tensor types: they come from the header. It speaks
  for its file only: another file of the repository may have another verdict.
- Chat templates are tried as each engine tries them when a model loads:
  llama-server's own engine for GGUF models, minijinja for candle.
- Memory: the weights against the memory above, with a fifth more for the
  working memory, as the app estimates it (`estimate_memory_fit`).
