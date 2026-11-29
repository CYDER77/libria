# Task runner for LibrIA. Run `just` to list the recipes.

# List the available recipes.
default:
    @just --list

# Check formatting without changing files (run `cargo fmt --all` to fix).
fmt:
    cargo fmt --all --check

# Features checked by `lint` and `test`. Not `--all-features`: the GPU
# features of libria-llama (cuda, vulkan) need toolkits most machines lack.
features := "libria-application/test-support"

# Run clippy on all crates and targets, treating every warning as an error.
lint:
    cargo clippy --workspace --all-targets --features {{features}} -- -D warnings

# Tests that need a real model file are skipped here; see `test-model`.
# Run all tests: unit, integration and doc tests.
test:
    cargo test --workspace --features {{features}}

# The model's path is read from LIBRIA_TEST_MODEL (crates/libria-llama/README.md
# suggests one). Extra arguments go to cargo: `just test-model --features vulkan`.
# Run the tests that need a real GGUF chat model.
test-model *cargo_args:
    @test -n "${LIBRIA_TEST_MODEL:-}" || { echo "Set LIBRIA_TEST_MODEL to the path of a GGUF chat model (see crates/libria-llama/README.md)." >&2; exit 1; }
    cargo test -p libria-llama --test real_model {{cargo_args}} -- --ignored

# Check advisories, licences, bans and sources of the dependency graph.
deny:
    cargo deny check

# Everything a change must pass before it is committed.
ci: fmt lint test deny
