use std::io;
use std::path::Path;

/// Why the tool could not do what was asked. The texts are for the
/// developer who runs it.
#[derive(Debug, thiserror::Error)]
pub enum EngineToolError {
    /// The command line asks for something the tool does not do.
    #[error("{0}")]
    Usage(String),
    /// A file or a folder could not be read, written or moved.
    #[error("{path}: {reason}")]
    File {
        /// Which one.
        path: String,
        /// What the system said.
        reason: String,
    },
    /// The pin or the capabilities file does not say what it should.
    #[error("{0}")]
    Invalid(String),
    /// The pin has no engine for this platform and variant.
    #[error("no engine is pinned for {platform}, variant {variant}: known are {known}")]
    NotPinned {
        /// The platform asked for, such as `linux-x86_64`.
        platform: String,
        /// The variant asked for, such as `vulkan`.
        variant: String,
        /// The engines the pin has, as `platform/variant`.
        known: String,
    },
    /// What was downloaded or unpacked is not what was pinned.
    #[error("{what}: expected SHA-256 {expected}, got {actual}")]
    ChecksumMismatch {
        /// What was checked.
        what: String,
        /// The pinned checksum.
        expected: String,
        /// The one found.
        actual: String,
    },
    /// An archive lacks a file the engine needs.
    #[error("no file named {0} in the engine")]
    MissingFile(String),
    /// A program the tool runs (curl, tar, git, cmake, the engine itself)
    /// could not run, or failed.
    #[error("{program}: {reason}")]
    Program {
        /// Which one.
        program: String,
        /// Its exit status, or why it did not start.
        reason: String,
    },
    /// llama.cpp's sources are not laid out as expected.
    #[error("llama.cpp's sources: {0}")]
    Source(String),
}

impl EngineToolError {
    /// The failure of an operation on the file or folder at `path`.
    pub fn file(path: &Path, error: &io::Error) -> Self {
        Self::File {
            path: path.display().to_string(),
            reason: error.to_string(),
        }
    }
}
