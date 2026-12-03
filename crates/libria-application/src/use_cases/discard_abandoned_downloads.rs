use std::path::PathBuf;
use std::time::Duration;

use crate::ApplicationError;
use crate::ports::{Clock, DownloadList, ModelDownloader, SavedDownload};

/// How long a partial download stays on disk without being written to
/// before it counts as abandoned: long enough to continue it after a
/// weekend away, short enough not to keep gigabytes no one will finish.
pub const ABANDONED_AFTER: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// Use case, run as the app starts: deletes the partial downloads no one
/// has written to for [`ABANDONED_AFTER`], to give their space back, and
/// gives their paths. A more recent one is kept, for the next download of
/// its file to continue. A download kept in `list` whose bytes are
/// deleted is forgotten with them; one that never got a byte stays, as
/// the user asked for it.
pub fn discard_abandoned_downloads(
    downloader: &mut dyn ModelDownloader,
    list: &mut dyn DownloadList,
    clock: &dyn Clock,
) -> Result<Vec<PathBuf>, ApplicationError> {
    let kept = list.load()?;
    // Measured before and after, since the downloader names the files it
    // deleted by their paths, which only it knows how to make.
    let had_bytes: Vec<bool> = kept
        .iter()
        .map(|download| has_bytes(downloader, download))
        .collect();
    let cutoff = clock.now().earlier_by(ABANDONED_AFTER);
    let discarded = downloader.discard_partials_written_before(cutoff)?;
    let still: Vec<SavedDownload> = kept
        .iter()
        .zip(had_bytes)
        .filter(|(download, had)| !had || has_bytes(downloader, download))
        .map(|(download, _)| download.clone())
        .collect();
    if still.len() < kept.len() {
        list.replace(&still)?;
    }
    Ok(discarded)
}

/// Whether an earlier download of `download`'s file left bytes on disk. A
/// partial file that cannot be measured counts as some: it is not known
/// to be gone.
fn has_bytes(downloader: &dyn ModelDownloader, download: &SavedDownload) -> bool {
    downloader
        .partial_size(&download.file)
        .map_or(true, |bytes| bytes > 0)
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelFile, RemoteFile, RepositoryId, Sha256, Timestamp};

    use super::*;
    use crate::fakes::{FakeClock, FakeDownloadList, FakeModelDownloader};
    use crate::ports::{DownloadList, SavedDownload};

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

        let discarded =
            discard_abandoned_downloads(&mut downloader, &mut FakeDownloadList::default(), &clock)
                .unwrap();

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

        let discarded =
            discard_abandoned_downloads(&mut downloader, &mut FakeDownloadList::default(), &clock)
                .unwrap();

        assert_eq!(discarded, [] as [PathBuf; 0]);
        assert_eq!(
            downloader.bytes_on_disk(&remote_file("just-in-time.gguf")),
            1_000
        );
        assert_eq!(downloader.bytes_on_disk(&remote_file("recent.gguf")), 1_000);
    }

    fn saved(name: &str) -> SavedDownload {
        SavedDownload {
            file: remote_file(name),
            licence: None,
        }
    }

    #[test]
    fn a_download_kept_whose_bytes_were_discarded_is_forgotten_with_them() {
        let downloader = FakeModelDownloader::default();
        let downloader = partial_written(downloader, "old.gguf", 4 * DAY_MILLIS);
        let mut downloader = partial_written(downloader, "recent.gguf", DAY_MILLIS);
        let mut list = FakeDownloadList::holding(&[
            saved("old.gguf"),
            saved("never-started.gguf"),
            saved("recent.gguf"),
        ]);
        let clock = FakeClock::at(Timestamp::from_unix_millis(NOW));

        discard_abandoned_downloads(&mut downloader, &mut list, &clock).unwrap();

        assert_eq!(
            list.load().unwrap(),
            [saved("never-started.gguf"), saved("recent.gguf")]
        );
    }
}
