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
        let is_digest = hex.len() == Self::HEX_DIGITS && hex.chars().all(|c| c.is_ascii_hexdigit());
        if !is_digest {
            return Err(DomainError::InvalidChecksum);
        }
        Ok(Self(hex.to_ascii_lowercase()))
    }

    /// The digest as 64 lowercase hexadecimal digits.
    pub fn as_hex(&self) -> &str {
        &self.0
    }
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
}
