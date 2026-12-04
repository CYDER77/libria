use std::path::PathBuf;
use std::time::Duration;

use libria_domain::RemotePackage;

use super::download::discard_all;
use crate::ApplicationError;
use crate::ports::{Clock, DownloadList, ModelDownloader};

/// How long a partial download stays on disk without being written to
/// before it counts as abandoned: long enough to continue it after a
/// weekend away, short enough not to keep gigabytes no one will finish.
pub const ABANDONED_AFTER: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// Use case, run as the app starts: deletes the partial downloads no one
/// has written to for [`ABANDONED_AFTER`], to give their space back, and
/// gives their paths. A more recent one is kept, for the next download of
/// its file to continue. A download kept in `list` that lost bytes is
/// forgotten, and the files of its model already complete are deleted
/// too: a model is downloaded whole or not at all. One that never got a
/// byte stays, as the user asked for it.
pub fn discard_abandoned_downloads(
    downloader: &mut dyn ModelDownloader,
    list: &mut dyn DownloadList,
    clock: &dyn Clock,
) -> Result<Vec<PathBuf>, ApplicationError> {
    let kept = list.load()?;
    // Measured before and after, since the downloader names the files it
    // deleted by their paths, which only it knows how to make.
    let before: Vec<Option<u64>> = kept
        .iter()
        .map(|download| measure(downloader, &download.package))
        .collect();
    let cutoff = clock.now().earlier_by(ABANDONED_AFTER);
    let discarded = downloader.discard_partials_written_before(cutoff)?;
    let mut still = Vec::with_capacity(kept.len());
    for (download, before) in kept.iter().zip(before) {
        if lost_bytes(before, measure(downloader, &download.package)) {
            discard_all(downloader, &download.package)?;
        } else {
            still.push(download.clone());
        }
    }
    if still.len() < kept.len() {
        list.replace(&still)?;
    }
    Ok(discarded)
}

/// The bytes earlier downloads left on disk of the files of `package`, or
/// `None` when one cannot be measured.
fn measure(downloader: &dyn ModelDownloader, package: &RemotePackage) -> Option<u64> {
    package
        .files()
        .map(|file| downloader.bytes_on_disk(&file).ok())
        .sum()
}

/// Whether fewer bytes are on disk after than before. Bytes that could
/// not be measured are not known to be gone.
fn lost_bytes(before: Option<u64>, after: Option<u64>) -> bool {
    matches!((before, after), (Some(before), Some(after)) if after < before)
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        GitBlobSha1, ModelFile, ModelFormat, ModelPackage, RemoteFile, RepositoryId, Sha256,
        Timestamp,
    };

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

    /// The GGUF model of the file `name`.
    fn gguf(name: &str) -> RemotePackage {
        let file = remote_file(name);
        RemotePackage {
            repository: file.repository,
            package: ModelPackage::new(ModelFormat::Gguf, vec![file.file]).unwrap(),
        }
    }

    /// A safetensors model of two files: 4,000 bytes of weights and a
    /// 500-byte configuration.
    fn safetensors() -> RemotePackage {
        let files = vec![
            ModelFile::new(
                "model.safetensors",
                4_000,
                Sha256::from_hex(&"ef".repeat(32)).unwrap(),
            )
            .unwrap(),
            ModelFile::new(
                "config.json",
                500,
                GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap(),
            )
            .unwrap(),
        ];
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap(),
            package: ModelPackage::new(ModelFormat::Safetensors, files).unwrap(),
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
        assert_eq!(downloader.bytes_on_disk(&remote_file("old.gguf")), Ok(0));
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
            Ok(1_000)
        );
        assert_eq!(
            downloader.bytes_on_disk(&remote_file("recent.gguf")),
            Ok(1_000)
        );
    }

    fn saved(name: &str) -> SavedDownload {
        SavedDownload {
            package: gguf(name),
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

    #[test]
    fn a_model_whose_partial_file_was_discarded_loses_its_complete_files_too() {
        let model = safetensors();
        let files: Vec<RemoteFile> = model.files().collect();
        let mut downloader = FakeModelDownloader::default()
            .with_partial_file(&files[0], 4_000)
            .with_partial_file_written_at(
                &files[1],
                200,
                Timestamp::from_unix_millis(NOW - 4 * DAY_MILLIS),
            );
        let saved = SavedDownload {
            package: model,
            licence: None,
        };
        let mut list = FakeDownloadList::holding(&[saved]);
        let clock = FakeClock::at(Timestamp::from_unix_millis(NOW));

        discard_abandoned_downloads(&mut downloader, &mut list, &clock).unwrap();

        assert_eq!(downloader.bytes_on_disk(&files[0]), Ok(0));
        assert_eq!(downloader.bytes_on_disk(&files[1]), Ok(0));
        assert_eq!(list.load(), Ok(vec![]));
    }
}
