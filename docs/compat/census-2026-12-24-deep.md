# Compatibility census, 2026-12-24

How many of the hub's most downloaded models LibrIA can run, judged by the
verdict the app uses (`libria_domain::judge`) from the facts the hub gives,
then, for GGUF, from the header of each repository's best file. Written by
`just census --deep`; the table of every repository is [census-2026-12-24-deep.csv](census-2026-12-24-deep.csv).

- Commit: 057590e, with changes not committed
- Engines:
  - GGUF: llama.cpp b13368 (llama-server), 153 chat architectures, 35 known as no chat model's, 37 tensor types
  - safetensors: candle 0.11.1, 1 chat architectures, 0 known as no chat model's, 11 tensor types
- Memory: 62.1 GiB, the memory of the machine that ran the census
- Lists: the 200 most downloaded GGUF repositories and the 200 most downloaded safetensors repositories, as Discover lists them, then the watch list (compat/watchlist.toml), apart.

## Verdicts

| Verdict | GGUF | safetensors | Both lists |
|---|---|---|---|
| Usable | 15 (7.5 %) | 17 (8.5 %) | 32 (8.0 %) |
| Usable with warnings | 141 (70.5 %) | 5 (2.5 %) | 146 (36.5 %) |
| Unusable | 44 (22.0 %) | 178 (89.0 %) | 222 (55.5 %) |
| Not judged | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Total | 200 | 200 | 400 |

## What the headers changed

In the GGUF list, each repository judged by the header of its best file, against
the verdict the hub's facts alone give that file.

Headers read: 195. Too long to read: 0. Not asked for: 5.
Verdicts changed: 37.

| Repository | File | From the hub's facts | From the header |
|---|---|---|---|
| AtomicChat/Qwen4-35B-A3B-Uncensored-GGUF | Qwen4-35B-A3B-Uncensored-Q8_0-00001-of-00002.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model, tight memory |
| SC117/Qwen4-35B-A3B-abliterated-UD-GGUF | UD-Q8_K_XL/Qwen4-35B-A3B-abliterated-UD-Q8_K_XL-00001-of-00002.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model, tight memory |
| unsloth/Qwen3.8-Flash-Next-GGUF | UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00003.gguf | Usable with warnings: very coarse quantization, reasoning model, tight memory | Unusable: too large for this machine |
| ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-GGUF | Q2_0/Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00002.gguf | Usable with warnings: coarse quantization, reasoning model, tight memory | Unusable: too large for this machine |
| ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF | ngram/Qwen4-35B-A3B-ngram-BF16.gguf | Not judged: architecture, chat template | Unusable: missing files |
| huihui-ai/Huihui-Qwen4-35B-A3B-abliterated-GGUF | unsloth/UD-Q8_K_XL/Qwen4-35B-A3B-UD-Q8_K_XL-00001-of-00002.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model, tight memory |
| agentionai/Qwen3.8-Flash-Next-Gyro-GGUF | Qwen3.8-Flash-Next-PLE-IQ4_NL-GyroS.gguf | Usable with warnings: reasoning model | Unusable: companion file |
| dealignai/Qwen4-35B-A3B-UNCENSORED-GGUF | engram/Qwen4-35B-A3B-engram-BF16.gguf | Usable with warnings: reasoning model | Unusable: companion file |
| SC117/Qwen3.8-Flash-Next-GSQ-RCO-abliterated-GGUF | Q2_0/Qwen3.8-Flash-Next-GSQ-RCO-abliterated-Q2_0-00001-of-00002.gguf | Unusable: too large for this machine | Unusable: too large for this machine |
| OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF | Qwen4-35B-A3B-Uncensored-Heretic-v3-UD-Q8_K_XL-00001-of-00002.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model, tight memory |
| ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF | Swift-Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00002.gguf | Usable with warnings: coarse quantization, reasoning model, tight memory | Unusable: too large for this machine |
| prism-ml/Ternary-Bonsai-2-9B-gguf | Ternary-Bonsai-2-9B-PQ2_0-MTP-Q8_0.gguf | Not judged: architecture, chat template | Unusable: unknown tensor type (142) |
| strata-engine/Qwen4-35B-A3B-Strata | Qwen4-35B-A3B-PLE-Q4.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| peasantsmith/GLM-5.3-Flash-Maya-GGUF | vision/GLM-5.3-Flash-vocab.gguf | Not judged: architecture, tensor types, chat template | Unusable: companion file |
| peculiar-ragdoll/Tiel-Coder-35B-A3B-GGUF-MTP | Tiel-Coder-35B-A3B-MTP-UD-Q8_K_XL.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model |
| DeepBeepMeep/MiniMax-H3 | Qwen3-VL-32B-Instruct/qwen3vl-32B-MiniMax-H3-Q2_K.gguf | Unusable: no chat template | Unusable: companion file |
| DeepBeepMeep/Wan2.1 | Qwen3_8_Flash_Next/Qwen3.8-Flash-Next-vision-BF16.gguf | Unusable: no chat template | Unusable: companion file |
| huihui-ai/Huihui-Qwen3.8-Flash-Next-abliterated-v2-GGUF | patch-unsloth/patch-unsloth-all/Huihui-Qwen3.8-Flash-Next-abliterated-patch-all.gguf | Not judged: architecture, tensor types, chat template | Unusable: not a chat model ((none named)) |
| ISTA-DASLab/DeepSeek-V4.1-Flash-1017-GSQ-RCO-GGUF | DeepSeek-V4.1-Flash-Engram-IQ4_NL.gguf | Unusable: too large for this machine | Unusable: missing files |
| cdiamond/Qwen3.8-27B-iMatrix-NVFP4-MTP-GGUF | Qwen3.8-27B-iMatrix-NVFP4-MTP.gguf | Not judged: architecture, tensor types, chat template | Usable with warnings: reasoning model |
| ornith-ai/Ornith-1.5-397B-GGUF | Ornith-1.5-397B-Q4_K_M.gguf | Unusable: too large for this machine | Unusable: too large for this machine |
| Jackrong/Qwopus3.8-27B-Flash-V2-GGUF | Qwopus3.8-27B-Flash-V2-MTP-Q8_0.gguf | Not judged: architecture, chat template | Usable with warnings: reasoning model |
| SC117/Qwen4-35B-A3B-abliterated-Strata | Qwen4-35B-A3B-PLE-Q4.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-Coder-GGUF | IQ1_M/Qwen3.8-Flash-Next-GSQ-RCO-IQ1_M-00001-of-00002.gguf | Usable with warnings: very coarse quantization, reasoning model, tight memory | Usable with warnings: reasoning model |
| prism-ml/Ternary-Bonsai-2-27B-gguf | Ternary-Bonsai-2-27B-F16.gguf | Usable with warnings: reasoning model, tight memory | Usable with warnings: reasoning model |
| AtomicChat/Qwen3.8-Flash-Next-GGUF | Qwen3.8-Flash-Next-AD-3.84bpw-IQ4_XS-M64-00001-of-00003.gguf | Unusable: too large for this machine | Unusable: too large for this machine |
| Serveurperso/ACE-Step-1.5-GGUF | acestep-5Hz-lm-0.6B-Q8_0.gguf | Unusable: unknown architecture (acestep-lm) | Unusable: companion file |
| Maximilian228/Qwen3.8-Flash-Next-NVFP4-GPTQ-Strata | token-embd-bf16.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| DeepBeepMeep/LTX-2 | ltx-2.3-22b-distilled-Q4_K_M_light.gguf | Unusable: unknown architecture (ltxv) | Unusable: companion file |
| antirez/deepseek-v4.1-flash-gguf | DeepSeek-V4.1-Flash-1017-Vision.gguf | Unusable: unknown architecture (deepseek4-vision) | Unusable: companion file |
| prism-ml/Ternary-Bonsai-2-4B-gguf | Ternary-Bonsai-2-4B-PQ2_0-MTP-Q8_0.gguf | Not judged: architecture, chat template | Unusable: unknown tensor type (142) |
| Maximilian228/Qwen3.8-Flash-Next-NVIDIA-NVFP4-Strata | token-embd-bf16.gguf | Unusable: unknown architecture (strata-ple) | Unusable: companion file |
| dendriteholdings/Ingot-genesis-Affine-9B-6GB | Ingot-genesis-Affine-9B-6GB.gguf | Not judged: tensor types | Usable with warnings: reasoning model |
| Kujirachan/Underdog-Saluki-27B-1.0-MTP-Abliterated-GGUF | Underdog-Saluki-27B-1.0-IQ2-mix-MTP-abliterated.gguf | Not judged: tensor types | Usable with warnings: coarse quantization, reasoning model |
| agentionai/Qwen3.8-Flash-Next-Gyro-abliterated-Huihui-GGUF | Qwen3.8-Flash-Next-Gyro-M-abliterated-TQ2_0-noPLE.gguf | Usable with warnings: coarse quantization, reasoning model | Unusable: unknown tensor type (144) |
| mudler/Ornith-1.5-35B-A3B-APEX-MTP-GGUF | Ornith-1.5-35B-A3B-APEX-MTP-I-Balanced.gguf | Not judged: architecture, tensor types, chat template | Usable with warnings: reasoning model |
| Serveurperso/YuE2-GGUF | SheetSage2-Q8_0.gguf | Unusable: unknown architecture (mert2) | Unusable: companion file |

## Reasons

Why the unusable repositories are: the first reason checked, in this order.

| Reason | GGUF | safetensors | Both lists |
|---|---|---|---|
| Companion file | 15 (7.5 %) | 0 (0.0 %) | 15 (3.8 %) |
| Missing files | 4 (2.0 %) | 22 (11.0 %) | 26 (6.5 %) |
| Damaged file | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Not a chat model | 4 (2.0 %) | 0 (0.0 %) | 4 (1.0 %) |
| Unknown architecture | 3 (1.5 %) | 131 (65.5 %) | 134 (33.5 %) |
| Safetensors quantization not supported | 0 (0.0 %) | 10 (5.0 %) | 10 (2.5 %) |
| Unknown tensor type | 3 (1.5 %) | 0 (0.0 %) | 3 (0.8 %) |
| No chat template | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Chat template not supported | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Gated repository | 1 (0.5 %) | 15 (7.5 %) | 16 (4.0 %) |
| Too large for this machine | 14 (7.0 %) | 0 (0.0 %) | 14 (3.5 %) |

## Warnings

What the usable repositories come with.

| Warning | GGUF | safetensors | Both lists |
|---|---|---|---|
| Very coarse quantization | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Coarse quantization | 3 (1.5 %) | 0 (0.0 %) | 3 (0.8 %) |
| Reasoning model | 141 (70.5 %) | 3 (1.5 %) | 144 (36.0 %) |
| Tight memory | 6 (3.0 %) | 3 (1.5 %) | 9 (2.2 %) |

## Facts not known

What the repositories not judged lack.

| Fact | GGUF | safetensors | Both lists |
|---|---|---|---|
| Files | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Architecture | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Tensor types | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Chat template | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |
| Access | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |

## Architectures no engine runs

The 20 that make the most repositories unusable, most often first.

| Architecture | Format | Repositories |
|---|---|---|
| qwen3 | safetensors | 23 |
| llama | safetensors | 19 |
| qwen3_5_moe | safetensors | 16 |
| qwen3_5 | safetensors | 11 |
| nemotron_h | safetensors | 8 |
| qwen3_moe | safetensors | 6 |
| gpt2 | safetensors | 4 |
| phi3 | safetensors | 4 |
| deepseek_v3 | safetensors | 3 |
| gpt_neox | safetensors | 3 |
| gpt_oss | safetensors | 3 |
| nemochonk | GGUF | 3 |
| qwen3_next | safetensors | 3 |
| bloom | safetensors | 2 |
| deepseek_v4 | safetensors | 2 |
| glm_moe_dsa | safetensors | 2 |
| mistral | safetensors | 2 |
| nemotron_labs_diffusion | safetensors | 2 |
| smollm3 | safetensors | 2 |
| bailing_hybrid | safetensors | 1 |

## Watch list

| Repository | Format | Verdict | Best file | Why watched |
|---|---|---|---|---|
| unsloth/Qwen3.8-27B-GGUF | GGUF | Usable with warnings: reasoning model | Qwen3.8-27B-UD-Q8_K_XL.gguf | Diagnosis points 4 and 5: a reasoning model; its 1-bit file answers nothing, its 2-bit one answers well. |
| ornith-ai/Ornith-1.5-9B-GGUF | GGUF | Usable with warnings: reasoning model | Ornith-1.5-9B-BF16.gguf | Diagnosis: not a failure, a reasoning model of the same family that should load. |
| unsloth/Inkling-2-Mini-GGUF | GGUF | Usable with warnings: reasoning model | Inkling-2-Mini-UD-Q8_K_XL.gguf | Diagnosis point 2: an architecture the bundled llama.cpp does not know, a template its built-in engine does not know. |
| unsloth/MiniMax-H3-GGUF | GGUF | Unusable: not a chat model ((none named)) | minimax_h3_fl2va_pruned-Q8_0.gguf | Diagnosis point 3: a video and audio model for stable-diffusion.cpp, in GGUF files without metadata. |
| unsloth/MiniMax-H3-GGUF | safetensors | Unusable: missing files (config.json) | vae/minimax_h3_audio_vae_fp32.safetensors | Diagnosis point 3: a video and audio model for stable-diffusion.cpp, in GGUF files without metadata. |
| unsloth/Qwen3.8-Flash-Next-GGUF | GGUF | Unusable: too large for this machine | UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00003.gguf | Diagnosis points 1 and 6: every quantization split, 67 GB at the smallest; its vision projector looked like the model. |
| ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-GGUF | GGUF | Unusable: too large for this machine | Q2_0/Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00002.gguf | Diagnosis point 1: every quantization split, only the vision projector offered. |
| SC117/Qwen3.8-Flash-Next-GSQ-RCO-abliterated-GGUF | GGUF | Unusable: too large for this machine | Q2_0/Qwen3.8-Flash-Next-GSQ-RCO-abliterated-Q2_0-00001-of-00002.gguf | Diagnosis point 1: every quantization split, only the vision projector offered. |
| DavidAU/Qwen3.8-Flash-Next-Turbo-Brilliance-50x-Reasoning-Instruct-GSQ-RCO-GGUF | GGUF | Unusable: too large for this machine | Qwen3.8-Flash-Next-GSQ-RCO-IQ3_S-00001-of-00002.gguf | Diagnosis point 1: every quantization split, only the vision projector offered. |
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
  the hub says too little of, and during every one; one per part of a split model.
  No header is read for a gated repository, a companion or a model without all its
  parts, already refused.
- What the hub answered is kept in compat/cache: `just census --offline` judges
  the same facts again after a change of the code.
- Gated repositories: the hub hides the checksums of their large files
  from whoever has not been granted access, as the census has not, and the
  catalogue leaves out a file without its checksum. A gated repository
  without a model file is counted as gated, not as missing files, and is
  not judged further: once the user is let in, LibrIA may still not run
  it, by its architecture for example (the table gives it).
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
- Memory: the weights against the memory above, as the app estimates it
  (`estimate_memory_fit`): with a conversation of the shortest window when a
  header read says what it takes, else with a fifth more.
