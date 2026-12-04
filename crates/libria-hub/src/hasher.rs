//! The checksum of a file being downloaded, computed as its bytes are
//! written, of the kind the hub publishes for it: the SHA-256 of a file
//! stored with Git LFS, the Git blob id of a small file stored in Git
//! itself.

use std::io;

use libria_domain::{Checksum, GitBlobSha1, Sha256};
use sha1::Digest;

/// A checksum computation, of either kind.
pub(crate) enum FileHasher {
    /// The SHA-256 of the file's content. Only this one is ever saved
    /// beside a partial file (see `saved_hash`): the files checked the
    /// other way are small enough to read back.
    Sha256(sha2::Sha256),
    /// The SHA-1 Git names a blob by: that of a header giving its size,
    /// then of its content.
    GitBlob(sha1::Sha1),
}

impl FileHasher {
    /// A computation of the kind of `expected`, for a file of `size`
    /// bytes, before any byte of it.
    pub(crate) fn like(expected: &Checksum, size: u64) -> Self {
        match expected {
            Checksum::Sha256(_) => Self::Sha256(sha2::Sha256::new()),
            Checksum::GitBlobSha1(_) => {
                let mut hasher = sha1::Sha1::new();
                hasher.update(format!("blob {size}\0").as_bytes());
                Self::GitBlob(hasher)
            }
        }
    }

    /// Takes the next `bytes` of the file.
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha256(hasher) => hasher.update(bytes),
            Self::GitBlob(hasher) => hasher.update(bytes),
        }
    }

    /// The checksum of every byte taken.
    pub(crate) fn finish(self) -> io::Result<Checksum> {
        let checksum = match self {
            Self::Sha256(hasher) => Sha256::from_hex(&hex(&hasher.finalize())).map(Checksum::from),
            Self::GitBlob(hasher) => {
                GitBlobSha1::from_hex(&hex(&hasher.finalize())).map(Checksum::from)
            }
        };
        checksum.map_err(io::Error::other)
    }
}

/// `bytes` in lowercase hexadecimal digits.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model's configuration, as small files kept in Git are.
    const CONFIG: &[u8] = b"{\"model_type\": \"qwen2\", \"hidden_size\": 896}\n";

    fn checksum_of(expected: &Checksum, content: &[u8]) -> Checksum {
        let mut hasher = FileHasher::like(expected, content.len() as u64);
        // In two pieces, as a download writes them.
        let (start, end) = content.split_at(10);
        hasher.update(start);
        hasher.update(end);
        hasher.finish().unwrap()
    }

    #[test]
    fn a_git_blob_id_is_the_one_git_gives_the_file() {
        // As `git hash-object` gives it.
        let blob = GitBlobSha1::from_hex("691f1cf4eca6fa4865727d25337367d171a0826d").unwrap();

        assert_eq!(
            checksum_of(&blob.clone().into(), CONFIG),
            Checksum::GitBlobSha1(blob)
        );
    }

    #[test]
    fn a_sha256_is_that_of_the_content_alone() {
        // As `sha256sum` gives it.
        let sha256 =
            Sha256::from_hex("c75895f2217d686d0f753c18778c933ad16a4b7b76fba087fb427b94070f574b")
                .unwrap();

        assert_eq!(
            checksum_of(&sha256.clone().into(), CONFIG),
            Checksum::Sha256(sha256)
        );
    }
}
