//! Reads what a GGUF model file says of its model in its header, the
//! metadata and the list of tensors that come before the weights.
//!
//! Pure parsing: the caller gets the bytes, from a file on disk, a file
//! being downloaded or a range asked of a server, and [`read_header`] says
//! either what they tell or how many more it needs.
//!
//! ```
//! use libria_gguf::{HeaderReading, read_header};
//!
//! // Four bytes tell a GGUF file from another, not yet what it holds.
//! assert!(read_header(b"PK\x03\x04").is_err());
//! assert!(matches!(
//!     read_header(b"GGUF"),
//!     Ok(HeaderReading::MoreNeeded(more)) if more >= 20
//! ));
//! ```

// Parsing needs no unsafe code; `forbid` cannot be overridden.
#![forbid(unsafe_code)]

mod facts;
mod header;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use header::{GgufError, HeaderReading, MAX_HEADER_BYTES, read_conversation, read_header};
