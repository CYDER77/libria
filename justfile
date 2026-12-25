# Task runner for LibrIA. Run `just` to list the recipes.

# List the available recipes.
default:
    @just --list

# Check formatting without changing files (run `cargo fmt --all` to fix).
fmt:
    cargo fmt --all --check

# Features checked by `lint` and `test`. Not `--all-features`: the GPU
# features of libria-candle (cuda, metal) need toolkits most machines lack.
features := "libria-application/test-support"

# Run clippy on all crates and targets, treating every warning as an error.
lint:
    cargo clippy --workspace --all-targets --features {{features}} -- -D warnings

# Tests that need a real model file are skipped here; see `test-model`.
# Run all tests: unit, integration and doc tests.
test:
    cargo test --workspace --features {{features}}

# The model's path is read from LIBRIA_TEST_MODEL
# (crates/libria-llama-server/README.md suggests one). llama-server is the
# usual variant unless LIBRIA_ENGINE names another; two at a time, as each
# takes every core.
# Run the tests that need a real GGUF chat model.
test-model: engine
    @test -n "${LIBRIA_TEST_MODEL:-}" || { echo "Set LIBRIA_TEST_MODEL to the path of a GGUF chat model (see crates/libria-llama-server/README.md)." >&2; exit 1; }
    cargo test -p libria-llama-server --test real_server -- --ignored --test-threads=2
    cargo test -p libria-desktop --test real_model -- --ignored

# The model folder's path is read from LIBRIA_TEST_SAFETENSORS_MODEL
# (crates/libria-candle/README.md suggests one). In release mode:
# unoptimised, candle writes some 65 times slower. Extra arguments go to
# cargo: `just test-safetensors --features cuda`.
# Run the tests that need a real safetensors chat model.
test-safetensors *cargo_args:
    @test -n "${LIBRIA_TEST_SAFETENSORS_MODEL:-}" || { echo "Set LIBRIA_TEST_SAFETENSORS_MODEL to the folder of a safetensors chat model (see crates/libria-candle/README.md)." >&2; exit 1; }
    cargo test --release -p libria-candle --test contract {{cargo_args}} -- --ignored

# The folder's path is read from LIBRIA_TEST_SAFETENSORS_FAMILIES
# (crates/libria-candle/README.md lists the models it must hold). One at a
# time: together they would take 20 GB. A few of them: `just test-families
# qwen3_5`.
# Run the tests that need a real model of each safetensors family.
test-families *names:
    @test -n "${LIBRIA_TEST_SAFETENSORS_FAMILIES:-}" || { echo "Set LIBRIA_TEST_SAFETENSORS_FAMILIES to the folder that holds the models (see crates/libria-candle/README.md)." >&2; exit 1; }
    cargo test --release -p libria-candle --test families -- --ignored --test-threads=1 {{names}}

# LIBRIA_TEST_THINKING_MODEL is a GGUF model that thinks, such as
# Qwen3.8-27B; LIBRIA_TEST_SAFETENSORS_THINKING_MODEL is the folder of a
# safetensors one. Either may be left out: the engine of the other is tried.
# Run the tests that need a real model that thinks before it answers.
test-thinking: engine
    @test -n "${LIBRIA_TEST_THINKING_MODEL:-}${LIBRIA_TEST_SAFETENSORS_THINKING_MODEL:-}" || { echo "Set LIBRIA_TEST_THINKING_MODEL to a GGUF model that thinks, LIBRIA_TEST_SAFETENSORS_THINKING_MODEL to the folder of a safetensors one, or both." >&2; exit 1; }
    test -z "${LIBRIA_TEST_THINKING_MODEL:-}" || cargo test -p libria-llama-server --test thinking_model -- --ignored
    test -z "${LIBRIA_TEST_SAFETENSORS_THINKING_MODEL:-}" || cargo test --release -p libria-candle --test thinking_model -- --ignored

# Both models' paths, as `test-model` and `test-safetensors` read them. In a development
# build, like `just dev`: the workspace optimises candle even there.
# Run the desktop test that chats with a GGUF model, then a safetensors one.
test-both-formats: engine
    @test -n "${LIBRIA_TEST_MODEL:-}" -a -n "${LIBRIA_TEST_SAFETENSORS_MODEL:-}" || { echo "Set LIBRIA_TEST_MODEL to a GGUF chat model and LIBRIA_TEST_SAFETENSORS_MODEL to a safetensors model's folder." >&2; exit 1; }
    cargo test -p libria-desktop --test both_formats -- --ignored

# They download from huggingface.co, so they need the network.
# Run the tests that reach the real Hugging Face hub.
test-hub:
    cargo test -p libria-hub --test real_hub -- --ignored

# On the system's own keychain, unlocked: each test makes an entry of its own
# and deletes it. GNOME Keyring asks for its password when it is locked.
# Run the tests that need the operating system's keychain.
test-keychain:
    cargo test -p libria-keychain --test real_keychain -- --ignored

# The hub's answers are kept in compat/cache: `just census --offline` judges
# the same facts again after a change of the code, `--refresh` asks for them
# again; `--deep` also reads one file header per GGUF repository, some 2 GB
# the first time; `--top N` and `--memory-gib N` change the lists'
# length and the memory (tools/census/README.md). Not part of `ci`: the first
# run needs the network, for a few minutes. Writes docs/compat/census-<date>.md
# and .csv.
# Count how many of the hub's most downloaded models LibrIA can run.
census *args: engine
    cargo run -p libria-census -- {{args}}

# The build of llama.cpp is pinned in engines/llama-server.toml. Without a
# variant, the default one of this machine: `just fetch-engine cpu` for
# another. Needs the network once: the archives are kept in engines/downloads.
# Download, verify and install the llama-server that runs GGUF models.
fetch-engine *variant:
    cargo run -p libria-engine -- fetch {{variant}}

# The variant of llama-server the app runs: LIBRIA_ENGINE, or the usual one
# of this system (`ServerProgram::DEFAULT_VARIANT`).
engine_variant := env("LIBRIA_ENGINE", if os() == "macos" { "metal" } else { "vulkan" })

# Done by every recipe that runs the app or the engine, never by `ci`, which
# needs none. A new pin is newer than what was installed before it.
# Install llama-server when it is missing or older than its pin.
engine:
    @test engines/installed/{{os()}}-{{arch()}}/{{engine_variant}}.sha256 -nt engines/llama-server.toml || just fetch-engine {{engine_variant}}

# For a machine no official archive fits. Needs git, cmake, a C++ compiler
# and the variant's own toolkit (CUDA, or the Vulkan SDK); takes minutes.
# Build the pinned llama-server from source: cpu, vulkan or cuda.
build-engine variant:
    cargo run -p libria-engine -- build {{variant}}

# Run it after changing the pin, then sort the new architectures by hand
# (tools/engine/README.md). Needs the network for llama.cpp's sources.
# Write engines/llama-server-capabilities.toml from llama.cpp's sources.
engine-capabilities:
    cargo run -p libria-engine -- capabilities

# Check advisories, licences, bans and sources of the dependency graph.
deny:
    cargo deny check

# The desktop app's frontend (Svelte, TypeScript, Vite) lives here.
web_dir := "apps/desktop"

# npm writes node_modules/.package-lock.json on each install, so a copy
# newer than package-lock.json means the packages are up to date.
# Install the frontend's npm packages, as package-lock.json pins them, when missing or stale.
web-deps:
    cd {{web_dir}} && { test node_modules/.package-lock.json -nt package-lock.json || npm ci; }

# Type-check the frontend (svelte-check, tsc), run its tests (Vitest) and build its bundle.
web: web-deps
    cd {{web_dir}} && npm run check && npm test && npm run build

# Start the desktop app; the frontend reloads on save, Rust rebuilds on save.
dev: web-deps engine
    cd {{web_dir}} && npm run tauri dev

# The executable lands in target/release/libria. No installer is made yet
# (bundle.active is false in tauri.conf.json): the executable runs the
# llama-server installed in this folder. Unlike `dev`, this build applies the
# window's Content Security Policy.
# Build the desktop app for release: optimised, with the frontend embedded.
build: web-deps engine
    cd {{web_dir}} && npm run tauri build

# Where a Linux desktop looks for the user's own applications and icons.
data_home := env("XDG_DATA_HOME", home_directory() / ".local/share")

# For the current user only, until there is an installer. It starts the app
# built in this folder, and gives its icon to the windows of `just dev` too:
# on Wayland, a window has no other. The README says how to remove it.
# Add LibrIA, built by `just build`, to the desktop's applications (Linux).
[linux]
install-launcher:
    @test -x target/release/libria || { echo "Run \`just build\` first: the launcher starts target/release/libria." >&2; exit 1; }
    install -Dm644 {{web_dir}}/src-tauri/icons/32x32.png "{{data_home}}/icons/hicolor/32x32/apps/libria.png"
    install -Dm644 {{web_dir}}/src-tauri/icons/64x64.png "{{data_home}}/icons/hicolor/64x64/apps/libria.png"
    install -Dm644 {{web_dir}}/src-tauri/icons/128x128.png "{{data_home}}/icons/hicolor/128x128/apps/libria.png"
    install -Dm644 {{web_dir}}/src-tauri/icons/128x128@2x.png "{{data_home}}/icons/hicolor/256x256/apps/libria.png"
    install -Dm644 {{web_dir}}/src-tauri/icons/icon.png "{{data_home}}/icons/hicolor/512x512/apps/libria.png"
    install -Dm644 {{web_dir}}/linux/libria.desktop "{{data_home}}/applications/libria.desktop"
    echo 'Exec="{{justfile_directory()}}/target/release/libria"' >> "{{data_home}}/applications/libria.desktop"

# Everything a change must pass before it is committed.
ci: fmt lint test web deny
