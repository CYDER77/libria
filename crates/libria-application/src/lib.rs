//! LibrIA application layer: use cases and ports.
//!
//! Use cases orchestrate the domain. Ports are the traits through which
//! they reach the outside world (models, storage, model hub); adapter
//! crates implement them. This crate depends on the domain only.

// The application layer must never need unsafe code; `forbid` cannot be
// overridden.
#![forbid(unsafe_code)]

mod error;

pub use error::ApplicationError;

pub mod account;
pub mod downloads;
pub mod engines;

// Compiled for this crate's own tests, and for other crates only when they
// enable the `test-support` feature, so fakes never ship in the app.
#[cfg(any(test, feature = "test-support"))]
pub mod contract;
#[cfg(any(test, feature = "test-support"))]
pub mod fakes;
pub mod ports;
pub mod queue;
pub mod use_cases;
