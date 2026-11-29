//! LibrIA application layer: use cases and ports.
//!
//! Use cases orchestrate the domain. Ports are the traits through which
//! they reach the outside world (models, storage, model hub); adapter
//! crates implement them. This crate depends on the domain only.

// The application layer must never need unsafe code; `forbid` cannot be
// overridden.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    // Placeholder that proves the test pipeline runs for this crate.
    // Remove it once the first real use-case test exists.
    #[test]
    fn crate_is_wired_into_the_workspace() {
        assert_eq!(env!("CARGO_PKG_NAME"), "libria-application");
    }
}
