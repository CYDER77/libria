use crate::DomainError;

/// The SHA-256 digest of a file's content. The catalogue gives the one a
/// file should have, and a download is kept only when the file written
/// on disk has the same, which proves it arrived whole and unchanged.
///
/// Kept as 64 lowercase hexadecimal digits, so two digests written in
/// different cases compare equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sha256(String);

impl Sha256 {
    /// A SHA-256 is 32 bytes, two hexadecimal digits each.
    const HEX_DIGITS: usize = 64;

    /// The digest written as `hex`, or [`DomainError::InvalidChecksum`]
    /// when it is not exactly 64 hexadecimal digits. Upper case is
    /// accepted.
    pub fn from_hex(hex: &str) -> Result<Self, DomainError> {
        lowercase_digest(hex, Self::HEX_DIGITS).map(Self)
    }

    /// The digest as 64 lowercase hexadecimal digits.
    pub fn as_hex(&self) -> &str {
        &self.0
    }
}

/// The id Git gives a file's content: the SHA-1 of the header
/// `blob <size in bytes>` and a zero byte, followed by the content. The
/// catalogue gives it for the small files it keeps in Git itself rather
/// than with Git LFS, such as a model's `config.json`, for which it
/// publishes no SHA-256. A download of such a file is checked against it.
///
/// SHA-1 no longer resists someone who crafts two contents with the same
/// digest; it still tells a damaged or truncated file, which is what the
/// check is for, the connection to the catalogue being encrypted.
///
/// Kept as 40 lowercase hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitBlobSha1(String);

impl GitBlobSha1 {
    /// A SHA-1 is 20 bytes, two hexadecimal digits each.
    const HEX_DIGITS: usize = 40;

    /// The id written as `hex`, or [`DomainError::InvalidChecksum`] when it
    /// is not exactly 40 hexadecimal digits. Upper case is accepted.
    pub fn from_hex(hex: &str) -> Result<Self, DomainError> {
        lowercase_digest(hex, Self::HEX_DIGITS).map(Self)
    }

    /// The id as 40 lowercase hexadecimal digits.
    pub fn as_hex(&self) -> &str {
        &self.0
    }
}

/// What a file's content must hash to, in whichever form the catalogue
/// gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checksum {
    /// The SHA-256 of the content, which the catalogue gives for the files
    /// it keeps with Git LFS: the weights, whatever their format.
    Sha256(Sha256),
    /// The Git id of the content, for the small files the catalogue keeps
    /// in Git itself.
    GitBlobSha1(GitBlobSha1),
}

impl Checksum {
    /// The digest in lowercase hexadecimal digits, whatever its kind.
    pub fn as_hex(&self) -> &str {
        match self {
            Self::Sha256(sha256) => sha256.as_hex(),
            Self::GitBlobSha1(blob) => blob.as_hex(),
        }
    }
}

impl From<Sha256> for Checksum {
    fn from(sha256: Sha256) -> Self {
        Self::Sha256(sha256)
    }
}

impl From<GitBlobSha1> for Checksum {
    fn from(blob: GitBlobSha1) -> Self {
        Self::GitBlobSha1(blob)
    }
}

/// `hex` in lower case when it is exactly `digits` hexadecimal digits,
/// otherwise [`DomainError::InvalidChecksum`].
fn lowercase_digest(hex: &str, digits: usize) -> Result<String, DomainError> {
    let is_digest = hex.len() == digits && hex.chars().all(|c| c.is_ascii_hexdigit());
    if !is_digest {
        return Err(DomainError::InvalidChecksum);
    }
    Ok(hex.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db";

    #[test]
    fn a_digest_keeps_its_hexadecimal_digits() {
        assert_eq!(Sha256::from_hex(DIGEST).unwrap().as_hex(), DIGEST);
    }

    #[test]
    fn an_upper_case_digest_is_kept_in_lower_case_and_equals_it() {
        let upper = Sha256::from_hex(&DIGEST.to_uppercase()).unwrap();

        assert_eq!(upper.as_hex(), DIGEST);
        assert_eq!(upper, Sha256::from_hex(DIGEST).unwrap());
    }

    #[test]
    fn a_digest_of_the_wrong_length_or_with_other_characters_is_rejected() {
        let wrong = [
            "",
            &DIGEST[..63],
            &format!("{DIGEST}0"),
            &format!("{}g", &DIGEST[..63]),
            &format!(" {}", &DIGEST[..63]),
        ];

        for hex in wrong {
            assert_eq!(
                Sha256::from_hex(hex),
                Err(DomainError::InvalidChecksum),
                "{hex:?}"
            );
        }
    }

    /// The Git blob id of Qwen2.5-0.5B-Instruct's `config.json`, as the
    /// hub lists it.
    const BLOB: &str = "0dbb161213629a23f0fc00ef286e6b1e366d180f";

    #[test]
    fn a_git_blob_id_keeps_its_hexadecimal_digits_in_lower_case() {
        let upper = GitBlobSha1::from_hex(&BLOB.to_uppercase()).unwrap();

        assert_eq!(upper.as_hex(), BLOB);
        assert_eq!(upper, GitBlobSha1::from_hex(BLOB).unwrap());
    }

    #[test]
    fn a_git_blob_id_of_the_wrong_length_or_with_other_characters_is_rejected() {
        let wrong = [
            "",
            &BLOB[..39],
            &format!("{BLOB}0"),
            &format!("{}g", &BLOB[..39]),
            DIGEST,
        ];

        for hex in wrong {
            assert_eq!(
                GitBlobSha1::from_hex(hex),
                Err(DomainError::InvalidChecksum),
                "{hex:?}"
            );
        }
    }

    #[test]
    fn a_checksum_is_either_kind_and_says_which() {
        let sha256 = Checksum::from(Sha256::from_hex(DIGEST).unwrap());
        let blob = Checksum::from(GitBlobSha1::from_hex(BLOB).unwrap());

        assert_eq!(sha256.as_hex(), DIGEST);
        assert_eq!(blob.as_hex(), BLOB);
        assert_ne!(sha256, blob);
        assert!(matches!(sha256, Checksum::Sha256(_)));
        assert!(matches!(blob, Checksum::GitBlobSha1(_)));
    }
}
