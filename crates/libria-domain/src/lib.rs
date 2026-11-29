//! LibrIA domain: the entities and business rules of the app.
//!
//! This crate is the centre of the hexagonal architecture. It performs no
//! I/O, starts no async runtime and depends on no framework, so its rules
//! can be tested in isolation and reused by any adapter.

// The domain must never need unsafe code; `forbid` cannot be overridden.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    // Placeholder that proves the test pipeline runs for this crate.
    // Remove it once the first real domain test exists.
    #[test]
    fn crate_is_wired_into_the_workspace() {
        assert_eq!(env!("CARGO_PKG_NAME"), "libria-domain");
    }
}
