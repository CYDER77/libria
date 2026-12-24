//! LibrIA model catalogue on the Hugging Face hub: the adapters that
//! implement the application's `ModelCatalog`, `ModelDownloader` and
//! `CatalogAccounts` ports with the official `hf-hub` crate.
//!
//! The ports block until they are done; `hf-hub`'s blocking API cannot
//! resume nor cancel a download, so this crate runs its async API on a
//! runtime of its own (see [`HubClient`]). Call the ports from a plain
//! thread, never from async code.
//!
//! No Hugging Face, reqwest or tokio type leaves this crate: callers only
//! see [`HubClient`], [`HubOptions`], [`HubCatalog`], [`HubDownloader`],
//! [`HubAccounts`], [`HubError`], [`RepositoryDetails`] and the ports' own types.

mod accounts;
mod catalog;
mod client;
mod config;
mod downloader;
mod facts;
mod failure;
mod hasher;
mod header;
mod privacy;
mod runtime;
mod saved_hash;

pub use accounts::HubAccounts;
pub use catalog::HubCatalog;
pub use client::{HubClient, HubError, HubOptions};
pub use downloader::HubDownloader;
pub use facts::RepositoryDetails;
pub use privacy::PRIVATE_ENVIRONMENT;
