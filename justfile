# Task runner for LibrIA. Run `just` to list the recipes.

# List the available recipes.
default:
    @just --list

# Check formatting without changing files (run `cargo fmt --all` to fix).
fmt:
    cargo fmt --all --check

# Run clippy on all crates and targets, treating every warning as an error.
lint:
    cargo clippy --workspace --all-targets --all-features -- -D warnings

# Run all tests: unit, integration and doc tests.
test:
    cargo test --workspace --all-features

# Check advisories, licences, bans and sources of the dependency graph.
deny:
    cargo deny check

# Everything a change must pass before it is committed.
ci: fmt lint test deny
