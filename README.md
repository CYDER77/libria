# LibrIA

LibrIA is an open-source desktop app to chat with large language models
running locally. You pick a model file (GGUF first), open one or more
conversations, and everything runs on your machine.

**Status:** early development. The repository holds the workspace
skeleton, the domain model and the first use cases; nothing is usable yet.

## Layout

The code follows a hexagonal (ports and adapters) architecture:

- `crates/libria-domain`: entities and business rules, no I/O:
  conversations and their turn-taking rules, messages, generation
  settings and model descriptors.
- `crates/libria-application`: use cases (load a model, send a message
  and stream the reply) and ports (traits, such as the inference engine),
  depends on the domain only. In-memory fakes of the ports, for tests,
  sit behind the `test-support` feature.

Adapter crates and the desktop app will be added later.

## Development

Prerequisites: [rustup](https://rustup.rs/), [just](https://just.systems/)
and [cargo-deny](https://github.com/EmbarkStudios/cargo-deny). The Rust
version and components are pinned in `rust-toolchain.toml`.

```sh
just        # list the recipes
just ci     # format check, clippy, tests and cargo-deny
```

`just deny` downloads the RustSec advisory database, so it needs network
access.

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT licence ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
licence, shall be dual licensed as above, without any additional terms or
conditions.
