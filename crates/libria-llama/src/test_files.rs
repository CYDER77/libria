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
        let file_name = format!("libria-llama-{}-{name}", std::process::id());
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
