//! The header of a GGUF file, read from its first bytes: those asked of the
//! hub for a file not downloaded, or those a download has written.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use libria_domain::FileHeader;
use libria_gguf::{HeaderReading, read_header};

/// What the first bytes of a file lead to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// They hold the whole header, or show that it makes no sense.
    Header(Box<FileHeader>),
    /// The header goes on: it needs at least this many bytes of the file,
    /// from its first.
    Longer(u64),
}

/// Reads `prefix`, the first bytes of a GGUF file of `file_bytes` bytes. A
/// header longer than its file is one of a file cut short: damaged.
pub(crate) fn read_start(prefix: &[u8], file_bytes: u64) -> Start {
    match read_header(prefix) {
        Ok(HeaderReading::Facts(facts)) => Start::Header(Box::new(FileHeader::Read(facts))),
        Ok(HeaderReading::MoreNeeded(more)) => {
            let needed = (prefix.len() as u64).saturating_add(more);
            if needed > file_bytes {
                Start::Header(Box::new(FileHeader::Damaged))
            } else {
                Start::Longer(needed)
            }
        }
        Err(error) => {
            tracing::info!("the first bytes of a file are no GGUF header: {error}");
            Start::Header(Box::new(FileHeader::Damaged))
        }
    }
}

/// Watches for the header of a file being downloaded, in the bytes it has
/// on disk.
pub(crate) struct HeaderWatch {
    /// How many bytes to wait for before reading the header again; `None`
    /// once it was read, or when the file has none.
    next_at: Option<u64>,
    file_bytes: u64,
}

impl HeaderWatch {
    /// Watches for the header of the file named `name`, of `file_bytes`
    /// bytes, if it is a GGUF file.
    pub(crate) fn of(name: &str, file_bytes: u64) -> Self {
        let is_gguf = Path::new(name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"));
        Self {
            next_at: is_gguf.then_some(1),
            file_bytes,
        }
    }

    /// The header, the first time the `written` bytes of the file at `path`
    /// hold it.
    ///
    /// Each try reads the header from its start, so the next one waits for a
    /// quarter more bytes: a header of 10 MB costs a few tries, and is known
    /// a couple of megabytes late at most. Bytes that cannot be read back do
    /// not cost the download: the header is then left alone, and the model
    /// is checked again before it loads.
    pub(crate) fn look(&mut self, path: &Path, written: u64) -> Option<FileHeader> {
        if self.next_at.is_none_or(|next_at| written < next_at) {
            return None;
        }
        let prefix = match first_bytes(path, written) {
            Ok(prefix) => prefix,
            Err(error) => {
                tracing::warn!(path = %path.display(), "could not read the header of a download: {error}");
                self.next_at = None;
                return None;
            }
        };
        match read_start(&prefix, self.file_bytes) {
            Start::Header(header) => {
                self.next_at = None;
                Some(*header)
            }
            Start::Longer(needed) => {
                let later = written.saturating_add(written / 4);
                self.next_at = Some(needed.max(later).min(self.file_bytes));
                None
            }
        }
    }
}

/// The first `count` bytes of the file at `path`.
fn first_bytes(path: &Path, count: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(count).read_to_end(&mut bytes)?;
    Ok(bytes)
}
