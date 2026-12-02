use std::path::PathBuf;
use std::time::Duration;

use crate::ApplicationError;
use crate::ports::{Clock, ModelDownloader};

/// How long a partial download stays on disk without being written to
/// before it counts as abandoned: long enough to continue it after a
/// weekend away, short enough not to keep gigabytes no one will finish.
pub const ABANDONED_AFTER: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// Use case, run as the app starts: deletes the partial downloads no one
/// has written to for [`ABANDONED_AFTER`], to give their space back, and
/// gives their paths. A more recent one is kept, for the next download of
/// its file to continue.
pub fn discard_abandoned_downloads(
    downloader: &mut dyn ModelDownloader,
    clock: &dyn Clock,
) -> Result<Vec<PathBuf>, ApplicationError> {
    let cutoff = clock.now().earlier_by(ABANDONED_AFTER);
    Ok(downloader.discard_partials_written_before(cutoff)?)
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelFile, RemoteFile, RepositoryId, Sha256, Timestamp};

    use super::*;
    use crate::fakes::{FakeClock, FakeModelDownloader};

    const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

    /// Now, for the tests below: ten days after the Unix epoch.
    const NOW: i64 = 10 * DAY_MILLIS;

    fn remote_file(name: &str) -> RemoteFile {
        RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            file: ModelFile::new(name, 4_000, Sha256::from_hex(&"ab".repeat(32)).unwrap()).unwrap(),
        }
    }

    /// A downloader holding a partial file of `name`, last written
    /// `millis_ago` before now.
    fn partial_written(
        downloader: FakeModelDownloader,
        name: &str,
        millis_ago: i64,
    ) -> FakeModelDownloader {
        downloader.with_partial_file_written_at(
            &remote_file(name),
            1_000,
            Timestamp::from_unix_millis(NOW - millis_ago),
        )
    }

    #[test]
    fn abandoned_downloads_are_those_untouched_for_three_days() {
        assert_eq!(ABANDONED_AFTER, Duration::from_secs(3 * 24 * 60 * 60));
    }

    #[test]
    fn a_partial_file_untouched_for_longer_than_that_is_discarded_and_named() {
        let mut downloader = partial_written(
            FakeModelDownloader::default(),
            "old.gguf",
            3 * DAY_MILLIS + 1,
        );
        let clock = FakeClock::at(Timestamp::from_unix_millis(NOW));

        let discarded = discard_abandoned_downloads(&mut downloader, &clock).unwrap();

        assert_eq!(
            discarded,
            [PathBuf::from(
                "/downloads/Qwen/Qwen2.5-0.5B-Instruct-GGUF/old.gguf.part"
            )]
        );
        assert_eq!(downloader.bytes_on_disk(&remote_file("old.gguf")), 0);
    }

    #[test]
    fn a_partial_file_written_within_that_time_is_kept_for_the_next_download() {
        let downloader = FakeModelDownloader::default();
        let downloader = partial_written(downloader, "just-in-time.gguf", 3 * DAY_MILLIS);
        let mut downloader = partial_written(downloader, "recent.gguf", DAY_MILLIS);
        let clock = FakeClock::at(Timestamp::from_unix_millis(NOW));

        let discarded = discard_abandoned_downloads(&mut downloader, &clock).unwrap();

        assert_eq!(discarded, [] as [PathBuf; 0]);
        assert_eq!(
            downloader.bytes_on_disk(&remote_file("just-in-time.gguf")),
            1_000
        );
        assert_eq!(downloader.bytes_on_disk(&remote_file("recent.gguf")), 1_000);
    }
}
