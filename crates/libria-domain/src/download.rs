use crate::DomainError;

/// How far a download has gone: the bytes on disk so far, out of the
/// file's size. A resumed download counts the bytes kept from before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    downloaded_bytes: u64,
    total_bytes: u64,
}

impl DownloadProgress {
    /// `downloaded_bytes` out of `total_bytes`, or
    /// [`DomainError::ProgressBeyondTotal`] when more bytes are downloaded
    /// than the file has.
    pub fn new(downloaded_bytes: u64, total_bytes: u64) -> Result<Self, DomainError> {
        if downloaded_bytes > total_bytes {
            return Err(DomainError::ProgressBeyondTotal);
        }
        Ok(Self {
            downloaded_bytes,
            total_bytes,
        })
    }

    /// No byte yet of a file of `total_bytes` bytes.
    pub fn none(total_bytes: u64) -> Self {
        Self {
            downloaded_bytes: 0,
            total_bytes,
        }
    }

    /// The bytes on disk so far.
    pub fn downloaded_bytes(self) -> u64 {
        self.downloaded_bytes
    }

    /// The file's size, in bytes.
    pub fn total_bytes(self) -> u64 {
        self.total_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_progress_keeps_its_counts() {
        let progress = DownloadProgress::new(250, 1_000).unwrap();

        assert_eq!(progress.downloaded_bytes(), 250);
        assert_eq!(progress.total_bytes(), 1_000);
    }

    #[test]
    fn a_download_not_started_has_no_byte_of_its_file() {
        let progress = DownloadProgress::none(1_000);

        assert_eq!(progress.downloaded_bytes(), 0);
        assert_eq!(progress.total_bytes(), 1_000);
    }

    #[test]
    fn a_finished_download_has_every_byte() {
        assert!(DownloadProgress::new(1_000, 1_000).is_ok());
    }

    #[test]
    fn more_bytes_than_the_file_has_is_rejected() {
        assert_eq!(
            DownloadProgress::new(1_001, 1_000),
            Err(DomainError::ProgressBeyondTotal)
        );
    }
}
