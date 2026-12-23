//! Temporary files for the tests, so they need no fixture on disk.

use std::path::{Path, PathBuf};

/// A file in the system's temporary folder, deleted when dropped.
pub(crate) struct TempFile {
    path: PathBuf,
}

impl TempFile {
    /// Writes `bytes` to a new temporary file. `name` must be unique among
    /// the tests, which run in parallel in the same process.
    pub(crate) fn with_bytes(name: &str, bytes: &[u8]) -> Self {
        let file_name = format!("libria-llama-server-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file_name);
        std::fs::write(&path, bytes).unwrap();
        Self { path }
    }

    /// Where the file is.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        // A leftover file in the temporary folder is harmless.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The type numbers GGUF writes before each metadata value.
pub(crate) mod gguf_type {
    pub(crate) const UINT8: u32 = 0;
    pub(crate) const INT16: u32 = 3;
    pub(crate) const UINT32: u32 = 4;
    pub(crate) const INT32: u32 = 5;
    pub(crate) const FLOAT32: u32 = 6;
    pub(crate) const BOOL: u32 = 7;
    pub(crate) const STRING: u32 = 8;
    pub(crate) const ARRAY: u32 = 9;
    pub(crate) const UINT64: u32 = 10;
}

/// The header of a GGUF file, built for the tests: metadata and tensor
/// descriptions, with no tensor data after them.
#[derive(Default)]
pub(crate) struct GgufBytes {
    metadata: Vec<u8>,
    metadata_count: u64,
    tensors: Vec<u8>,
    tensor_count: u64,
}

impl GgufBytes {
    /// Adds a text value.
    pub(crate) fn text(self, key: &str, value: &str) -> Self {
        let mut bytes = Vec::new();
        push_string(&mut bytes, value);
        self.value(key, gguf_type::STRING, &bytes)
    }

    /// Adds an unsigned 32-bit integer, the type GGUF files use for most
    /// counts.
    pub(crate) fn u32(self, key: &str, value: u32) -> Self {
        self.value(key, gguf_type::UINT32, &value.to_le_bytes())
    }

    /// Adds a list of texts, such as a vocabulary.
    pub(crate) fn texts(self, key: &str, values: &[&str]) -> Self {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&gguf_type::STRING.to_le_bytes());
        bytes.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            push_string(&mut bytes, value);
        }
        self.value(key, gguf_type::ARRAY, &bytes)
    }

    /// Adds a value of any type, given as the bytes that follow its type.
    pub(crate) fn value(mut self, key: &str, value_type: u32, bytes: &[u8]) -> Self {
        push_string(&mut self.metadata, key);
        self.metadata.extend_from_slice(&value_type.to_le_bytes());
        self.metadata.extend_from_slice(bytes);
        self.metadata_count += 1;
        self
    }

    /// Describes a tensor of four 32-bit floats named `name`.
    pub(crate) fn tensor(mut self, name: &str) -> Self {
        const FLOAT32: u32 = 0;
        push_string(&mut self.tensors, name);
        self.tensors.extend_from_slice(&1u32.to_le_bytes());
        self.tensors.extend_from_slice(&4u64.to_le_bytes());
        self.tensors.extend_from_slice(&FLOAT32.to_le_bytes());
        let offset = 16 * self.tensor_count;
        self.tensors.extend_from_slice(&offset.to_le_bytes());
        self.tensor_count += 1;
        self
    }

    /// The bytes of the header, in version 3 of the format.
    pub(crate) fn build(&self) -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&self.tensor_count.to_le_bytes());
        bytes.extend_from_slice(&self.metadata_count.to_le_bytes());
        bytes.extend_from_slice(&self.metadata);
        bytes.extend_from_slice(&self.tensors);
        bytes
    }
}

/// Writes a text as GGUF does: its length in bytes, then its bytes.
fn push_string(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}
