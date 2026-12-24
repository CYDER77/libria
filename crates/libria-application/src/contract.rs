//! Contract test suites: the rules every adapter of a port must follow,
//! written once and run against each implementation, fakes included, so
//! that a fake can never drift away from the real adapter it stands for.
//!
//! Each suite comes with a macro that writes one `#[test]` per rule in the
//! crate that invokes it. Compiled for this crate's own tests, and for
//! other crates only with the `test-support` feature, like the fakes.

pub mod conversation_repository;
pub mod download_list;
pub mod engine_description;
pub mod inference_engine;
pub mod model_catalog;
pub mod model_downloader;
pub mod model_library;
pub mod secret_store;
pub mod thinking_model;
