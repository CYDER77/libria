//! The SHA-256 of a partial file's first bytes, saved beside it, so that a
//! resumed download need not read back what it kept: hashing gigabytes
//! again takes seconds, minutes on a slow disk.
//!
//! `sha2` can save the state of a computation and take it up again
//! (`SerializableState`, from its low-level "hazmat" module), in a form
//! that only stays the same within its 0.11 series. So the file records
//! its format, the bytes it covers and a checksum of itself, and is
//! ignored whenever any of them does not match: the bytes are then read
//! back, as without it.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use sha2::Digest;
use sha2::digest::common::hazmat::{SerializableState, SerializedState};

/// What a saved state starts with: its format. A new `sha2` series, whose
/// saved states may differ, needs a new format.
const FORMAT: &[u8] = b"libria sha256 state 1 (sha2 0.11)\n";

/// The length of the checksum that ends a saved state.
const CHECK_LEN: usize = 32;

/// The SHA-256 computation of a partial file's first `covered` bytes,
/// ready to take more.
pub(crate) struct SavedHash {
    /// How many bytes of the partial file it has taken.
    pub(crate) covered: u64,
    /// The computation, as it stood after those bytes.
    pub(crate) hasher: sha2::Sha256,
}

/// Where the state of the partial file at `partial` is saved: beside it,
/// with `.state` added to its name.
pub(crate) fn state_path(partial: &Path) -> PathBuf {
    let mut name = partial.file_name().unwrap_or_default().to_os_string();
    name.push(".state");
    partial.with_file_name(name)
}

/// Whether `path` names a saved state (`<file>.part.state`).
pub(crate) fn is_state_path(path: &Path) -> bool {
    path.extension() == Some(OsStr::new("state"))
        && path
            .file_stem()
            .is_some_and(|stem| Path::new(stem).extension() == Some(OsStr::new("part")))
}

/// Saves `hasher`, the computation of the first `covered` bytes of the
/// partial file at `partial`, in place of the state saved before.
pub(crate) fn save(partial: &Path, covered: u64, hasher: &sha2::Sha256) -> io::Result<()> {
    let mut content = FORMAT.to_vec();
    content.extend_from_slice(&covered.to_le_bytes());
    content.extend_from_slice(&hasher.serialize());
    let check = sha2::Sha256::digest(&content);
    content.extend_from_slice(&check);
    fs::write(state_path(partial), content)
}

/// The state saved for the partial file at `partial`, if there is one,
/// whole and of this format.
pub(crate) fn load(partial: &Path) -> Option<SavedHash> {
    let content = fs::read(state_path(partial)).ok()?;
    let (body, check) = content.split_at_checked(content.len().checked_sub(CHECK_LEN)?)?;
    // A file cut short, or changed by anything else, fails here.
    if sha2::Sha256::digest(body).as_slice() != check {
        return None;
    }
    let (covered, state) = body.strip_prefix(FORMAT)?.split_first_chunk::<8>()?;
    let state = SerializedState::<sha2::Sha256>::try_from(state).ok()?;
    Some(SavedHash {
        covered: u64::from_le_bytes(*covered),
        hasher: sha2::Sha256::deserialize(&state).ok()?,
    })
}

/// Deletes the state saved for the partial file at `partial`; none there
/// is not an error.
pub(crate) fn remove(partial: &Path) -> io::Result<()> {
    match fs::remove_file(state_path(partial)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// A partial file's path in a temporary folder, with no file there.
    fn partial() -> (TempDir, PathBuf) {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("model.gguf.part");
        (folder, path)
    }

    fn hasher_of(bytes: &[u8]) -> sha2::Sha256 {
        let mut hasher = sha2::Sha256::new();
        hasher.update(bytes);
        hasher
    }

    #[test]
    fn the_state_is_saved_beside_the_partial_file() {
        let path = Path::new("/models/a/b/model.gguf.part");

        assert_eq!(
            state_path(path),
            Path::new("/models/a/b/model.gguf.part.state")
        );
        assert!(is_state_path(&state_path(path)));
        assert!(!is_state_path(path));
        assert!(!is_state_path(Path::new("/models/notes.state")));
    }

    #[test]
    fn a_saved_state_takes_the_computation_up_where_it_stopped() {
        let (_folder, path) = partial();
        save(&path, 5, &hasher_of(b"hello")).unwrap();

        let saved = load(&path).unwrap();
        let mut hasher = saved.hasher;
        hasher.update(b" world");

        assert_eq!(saved.covered, 5);
        assert_eq!(hasher.finalize(), sha2::Sha256::digest(b"hello world"));
    }

    #[test]
    fn no_state_damaged_or_of_another_format_is_none() {
        let (_folder, path) = partial();
        assert!(load(&path).is_none());
        save(&path, 5, &hasher_of(b"hello")).unwrap();
        let whole = fs::read(state_path(&path)).unwrap();

        let mut flipped = whole.clone();
        flipped[FORMAT.len()] ^= 1;
        let mut other_format = whole.clone();
        other_format[0] = b'L';
        for content in [
            &whole[..whole.len() - 1],
            &flipped,
            &other_format,
            b"".as_slice(),
        ] {
            fs::write(state_path(&path), content).unwrap();

            assert!(load(&path).is_none(), "{content:?}");
        }
    }

    #[test]
    fn removing_a_state_that_is_not_there_is_no_error() {
        let (_folder, path) = partial();

        assert!(remove(&path).is_ok());
    }
}
