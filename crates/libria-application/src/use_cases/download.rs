//! The four steps of a model download, so that the transfer can run on a
//! thread of its own: [`request_download`] queues it,
//! [`DownloadQueue::start_next`] hands it out, [`run_download`] (the only
//! step that touches the network) fetches and checks it, and
//! [`finish_download`] records it. [`cancel_download`] withdraws one.

use std::ops::ControlFlow;

use libria_domain::{DownloadProgress, LocalModel, RemoteFile};

use crate::ApplicationError;
use crate::downloads::{DownloadJob, DownloadKey, DownloadQueue, Ended, FinishedDownload, Stop};
use crate::ports::{Clock, DownloadOutcome, ModelDownloader, ModelLibrary};

/// Use case: the user asks to download `file`, from a repository
/// published under `licence` (as the catalogue's search gave it), once
/// they have accepted it. The download waits its turn in `queue`, counting
/// the bytes an earlier download left on disk, which it continues from. A
/// download paused or failed is queued again.
pub fn request_download(
    queue: &mut DownloadQueue,
    downloader: &dyn ModelDownloader,
    file: RemoteFile,
    licence: Option<String>,
) {
    // A partial file that cannot be measured counts as none: the download
    // itself will say what is wrong.
    let partial_bytes = downloader.partial_size(&file).unwrap_or(0);
    queue.request(file, licence, partial_bytes);
}

/// Use case, the transfer: fetches the job's file, continuing after the
/// bytes already on disk, and hands the progress to `on_progress` as the
/// bytes arrive. Touches nothing but the downloader, so it can run on a
/// thread of its own.
///
/// - It is refused with [`ApplicationError::NotEnoughDiskSpace`], before
///   anything is downloaded, when the disk cannot hold the bytes still
///   missing.
/// - Paused, it keeps what arrived; cancelled, it deletes it. It stops
///   after the piece being written once asked, and does not start when
///   asked before.
/// - Cut by a failure, it keeps what arrived, which the next attempt
///   continues.
/// - Complete, its SHA-256 is compared with the catalogue's: when they
///   differ the file is deleted ([`ApplicationError::ChecksumMismatch`]).
pub fn run_download(
    downloader: &mut dyn ModelDownloader,
    job: DownloadJob,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> FinishedDownload {
    let ended = transfer(downloader, &job, on_progress);
    FinishedDownload {
        id: job.id,
        file: job.file,
        licence: job.licence,
        ended,
    }
}

/// Fetches and checks the job's file, unless it was stopped before its
/// turn came; deletes what arrived when it is cancelled.
fn transfer(
    downloader: &mut dyn ModelDownloader,
    job: &DownloadJob,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<Ended, ApplicationError> {
    let fetched = match job.signal.stop() {
        Some(_) => Ok(DownloadOutcome::Cancelled),
        None => fetch(downloader, job, on_progress),
    };
    // Cancelled while it failed: what the user asked for wins.
    if job.signal.stop() == Some(Stop::Cancel) {
        downloader.discard(&job.file)?;
        return Ok(Ended::Cancelled);
    }
    match fetched? {
        DownloadOutcome::Cancelled => Ok(Ended::Paused),
        DownloadOutcome::Complete(downloaded) => {
            if downloaded.sha256 != *job.file.file.sha256() {
                downloader.discard(&job.file)?;
                return Err(ApplicationError::ChecksumMismatch);
            }
            Ok(Ended::Complete(downloaded.path))
        }
    }
}

/// Downloads the job's file once the disk is known to hold it, stopping
/// as soon as its signal is raised.
fn fetch(
    downloader: &mut dyn ModelDownloader,
    job: &DownloadJob,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<DownloadOutcome, ApplicationError> {
    check_disk_space(downloader, &job.file)?;
    let outcome = downloader.download(&job.file, &mut |progress| {
        on_progress(progress);
        match job.signal.stop() {
            Some(_) => ControlFlow::Break(()),
            None => ControlFlow::Continue(()),
        }
    })?;
    Ok(outcome)
}

/// Refuses a download when the disk cannot hold the bytes of `file` still
/// missing.
fn check_disk_space(
    downloader: &dyn ModelDownloader,
    file: &RemoteFile,
) -> Result<(), ApplicationError> {
    let already_on_disk = downloader.partial_size(file)?;
    let needed_bytes = file.file.size_bytes().saturating_sub(already_on_disk);
    let available_bytes = downloader.available_space()?;
    if available_bytes < needed_bytes {
        return Err(ApplicationError::NotEnoughDiskSpace {
            needed_bytes,
            available_bytes,
        });
    }
    Ok(())
}

/// Use case, last step: records how the download ended in `queue`. A
/// complete file enters the library with its licence, added at the time
/// the download ended, and is given back; it leaves the queue. A download
/// paused or failed stays in the queue, to be resumed.
pub fn finish_download(
    queue: &mut DownloadQueue,
    library: &mut dyn ModelLibrary,
    clock: &dyn Clock,
    finished: FinishedDownload,
) -> Option<LocalModel> {
    let FinishedDownload {
        id,
        file,
        licence,
        ended,
    } = finished;
    let (ended, added) = match ended {
        Ok(Ended::Complete(path)) => match add_to_library(library, clock, path, file, licence) {
            Ok(model) => (Ok(Ended::Complete(model.path().to_owned())), Some(model)),
            Err(error) => (Err(error), None),
        },
        other => (other, None),
    };
    queue.finish(id, &ended);
    added
}

/// Records the complete download of `file`, written at `path`, in the
/// library.
fn add_to_library(
    library: &mut dyn ModelLibrary,
    clock: &dyn Clock,
    path: std::path::PathBuf,
    file: RemoteFile,
    licence: Option<String>,
) -> Result<LocalModel, ApplicationError> {
    let model = LocalModel::downloaded(path, file, licence, clock.now())?;
    library.add(&model)?;
    Ok(model)
}

/// Use case: the user cancels the download of `key`. It leaves the queue,
/// and what it left on disk is deleted: at once when it is not running,
/// by [`run_download`] as it stops otherwise.
pub fn cancel_download(
    queue: &mut DownloadQueue,
    downloader: &mut dyn ModelDownloader,
    key: &DownloadKey,
) -> Result<(), ApplicationError> {
    if let Some(file) = queue.cancel(key) {
        downloader.discard(&file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelFile, RepositoryId, Sha256, Timestamp};

    use super::*;
    use crate::downloads::DownloadState;
    use crate::fakes::{FakeClock, FakeModelDownloader, FakeModelLibrary};
    use crate::ports::{DownloadError, LibraryError};

    /// The licence of the repository the file comes from.
    fn licence() -> Option<String> {
        Some("apache-2.0".to_owned())
    }

    /// When the downloads below end.
    fn clock() -> FakeClock {
        FakeClock::at(Timestamp::from_unix_millis(5_000))
    }

    /// A 4,000-byte file, which the downloaders below fetch 1,000 bytes at
    /// a time.
    fn remote_file() -> RemoteFile {
        RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            file: ModelFile::new(
                "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                4_000,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
            )
            .unwrap(),
        }
    }

    fn key() -> DownloadKey {
        DownloadKey::of(&remote_file())
    }

    fn downloader() -> FakeModelDownloader {
        FakeModelDownloader::default().in_steps_of(1_000)
    }

    /// A queue where the user asked for [`remote_file`].
    fn requested(downloader: &FakeModelDownloader) -> DownloadQueue {
        let mut queue = DownloadQueue::new();
        request_download(&mut queue, downloader, remote_file(), licence());
        queue
    }

    /// Starts the next download of `queue` and runs it; gives how it ended
    /// and the downloaded byte counts it reported.
    fn run_next(
        queue: &mut DownloadQueue,
        downloader: &mut FakeModelDownloader,
    ) -> (FinishedDownload, Vec<u64>) {
        let job = queue.start_next().unwrap();
        let mut reported = Vec::new();
        let finished = run_download(downloader, job, &mut |progress| {
            reported.push(progress.downloaded_bytes());
        });
        (finished, reported)
    }

    /// Runs the next download of `queue` and records its end; gives the
    /// model added, if any.
    fn download_next(
        queue: &mut DownloadQueue,
        downloader: &mut FakeModelDownloader,
        library: &mut FakeModelLibrary,
    ) -> Option<LocalModel> {
        let (finished, _) = run_next(queue, downloader);
        finish_download(queue, library, &clock(), finished)
    }

    /// The state of the only download of `queue`.
    fn only_state(queue: &DownloadQueue) -> DownloadState {
        let downloads: Vec<_> = queue.downloads().collect();
        assert_eq!(downloads.len(), 1, "{downloads:?}");
        downloads[0].state().clone()
    }

    fn library_models(library: &FakeModelLibrary) -> Vec<LocalModel> {
        library.list().unwrap()
    }

    #[test]
    fn a_request_counts_the_bytes_an_earlier_download_left() {
        let downloader = downloader().with_partial_file(&remote_file(), 1_500);

        let queue = requested(&downloader);

        let download = queue.downloads().next().unwrap();
        assert_eq!(download.state(), &DownloadState::Queued);
        assert_eq!(download.progress().downloaded_bytes(), 1_500);
        assert_eq!(download.licence(), Some("apache-2.0"));
    }

    #[test]
    fn a_complete_file_with_the_right_checksum_enters_the_library_and_leaves_the_queue() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);

        let added = download_next(&mut queue, &mut downloader, &mut library);

        let expected = LocalModel::downloaded(
            FakeModelDownloader::path_of(&remote_file()),
            remote_file(),
            licence(),
            Timestamp::from_unix_millis(5_000),
        )
        .unwrap();
        assert_eq!(added, Some(expected.clone()));
        assert_eq!(library_models(&library), [expected]);
        assert_eq!(queue.downloads().count(), 0);
        assert!(!queue.is_downloading());
    }

    #[test]
    fn the_progress_is_reported_as_the_bytes_arrive() {
        let mut downloader = downloader();
        let mut queue = requested(&downloader);

        let (_, reported) = run_next(&mut queue, &mut downloader);

        assert_eq!(reported, [1_000, 2_000, 3_000, 4_000]);
    }

    #[test]
    fn a_disk_without_room_for_the_file_is_refused_before_downloading() {
        let mut downloader = downloader().with_available_space(3_999);
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);

        let added = download_next(&mut queue, &mut downloader, &mut library);

        assert_eq!(added, None);
        assert_eq!(
            only_state(&queue),
            DownloadState::Failed(ApplicationError::NotEnoughDiskSpace {
                needed_bytes: 4_000,
                available_bytes: 3_999,
            })
        );
        assert_eq!(downloader.download_calls(), []);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_disk_with_exactly_room_for_the_file_is_enough() {
        let mut downloader = downloader().with_available_space(4_000);
        let mut queue = requested(&downloader);

        let added = download_next(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
        );

        assert!(added.is_some());
    }

    #[test]
    fn a_resumed_download_only_needs_room_for_the_bytes_still_missing() {
        let mut downloader = downloader()
            .with_partial_file(&remote_file(), 3_000)
            .with_available_space(1_000);
        let mut queue = requested(&downloader);

        let added = download_next(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
        );

        assert!(added.is_some());
    }

    #[test]
    fn a_file_whose_checksum_does_not_match_is_deleted_and_the_download_fails() {
        let other = Sha256::from_hex(&"cd".repeat(32)).unwrap();
        let mut downloader = downloader().serving_content_with(&remote_file(), other);
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);

        let added = download_next(&mut queue, &mut downloader, &mut library);

        assert_eq!(added, None);
        assert_eq!(
            only_state(&queue),
            DownloadState::Failed(ApplicationError::ChecksumMismatch)
        );
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 0);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_paused_download_keeps_its_bytes_and_stays_paused_with_its_progress() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        let id = job.id();

        let finished = run_download(&mut downloader, job, &mut |progress| {
            queue.report_progress(id, progress);
            if progress.downloaded_bytes() == 2_000 {
                queue.pause(&key());
            }
        });
        let added = finish_download(&mut queue, &mut library, &clock(), finished);

        assert_eq!(added, None);
        assert_eq!(only_state(&queue), DownloadState::Paused);
        let progress = queue.downloads().next().unwrap().progress();
        assert_eq!(progress.downloaded_bytes(), 2_000);
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 2_000);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_paused_download_resumed_continues_from_its_bytes_into_the_library() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        let paused = run_download(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 2_000 {
                queue.pause(&key());
            }
        });
        finish_download(&mut queue, &mut library, &clock(), paused);

        queue.resume(&key());
        let (finished, reported) = run_next(&mut queue, &mut downloader);
        let added = finish_download(&mut queue, &mut library, &clock(), finished);

        assert_eq!(downloader.download_calls()[1].from_byte, 2_000);
        assert_eq!(reported, [3_000, 4_000]);
        assert!(added.is_some());
        assert_eq!(queue.downloads().count(), 0);
    }

    #[test]
    fn a_cancelled_download_deletes_its_bytes_and_leaves_the_queue() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();

        let finished = run_download(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 2_000 {
                queue.cancel(&key());
            }
        });
        let added = finish_download(&mut queue, &mut library, &clock(), finished);

        assert_eq!(added, None);
        assert_eq!(queue.downloads().count(), 0);
        assert!(!queue.is_downloading());
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 0);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_download_stopped_before_its_turn_came_fetches_nothing() {
        let mut downloader = downloader().with_partial_file(&remote_file(), 1_500);
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        queue.pause(&key());

        let finished = run_download(&mut downloader, job, &mut |_| {});
        finish_download(
            &mut queue,
            &mut FakeModelLibrary::default(),
            &clock(),
            finished,
        );

        assert_eq!(downloader.download_calls(), []);
        assert_eq!(only_state(&queue), DownloadState::Paused);
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 1_500);
    }

    #[test]
    fn a_download_cancelled_before_its_turn_came_deletes_what_was_left() {
        let mut downloader = downloader().with_partial_file(&remote_file(), 1_500);
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        queue.cancel(&key());

        let finished = run_download(&mut downloader, job, &mut |_| {});
        finish_download(
            &mut queue,
            &mut FakeModelLibrary::default(),
            &clock(),
            finished,
        );

        assert_eq!(downloader.download_calls(), []);
        assert_eq!(queue.downloads().count(), 0);
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 0);
    }

    #[test]
    fn a_download_cut_by_the_network_keeps_its_bytes_and_fails() {
        let failure = DownloadError::Network("connection reset".to_owned());
        let mut downloader = downloader().dropping_connection_at(2_000, failure.clone());
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);

        let added = download_next(&mut queue, &mut downloader, &mut library);

        assert_eq!(added, None);
        assert_eq!(
            only_state(&queue),
            DownloadState::Failed(ApplicationError::Download(failure))
        );
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 2_000);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_finished_download_tells_its_failure_if_any() {
        let failure = DownloadError::Network("connection reset".to_owned());
        let mut downloader = downloader().dropping_connection_at(2_000, failure.clone());
        let mut queue = requested(&downloader);

        let mut library = FakeModelLibrary::default();

        let (failed, _) = run_next(&mut queue, &mut downloader);
        let failed_error = failed.error().cloned();
        finish_download(&mut queue, &mut library, &clock(), failed);
        queue.resume(&key());
        let (complete, _) = run_next(&mut queue, &mut downloader);

        assert_eq!(failed_error, Some(ApplicationError::Download(failure)));
        assert_eq!(complete.error(), None);
    }

    #[test]
    fn a_failed_download_asked_again_continues_from_its_bytes() {
        let failure = DownloadError::Network("connection reset".to_owned());
        let mut downloader = downloader().dropping_connection_at(2_000, failure);
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        download_next(&mut queue, &mut downloader, &mut library);

        request_download(&mut queue, &downloader, remote_file(), licence());
        let (finished, reported) = run_next(&mut queue, &mut downloader);
        let added = finish_download(&mut queue, &mut library, &clock(), finished);

        assert!(added.is_some());
        assert_eq!(downloader.download_calls()[1].from_byte, 2_000);
        assert_eq!(reported, [3_000, 4_000]);
    }

    #[test]
    fn a_complete_file_the_library_cannot_record_fails_the_download() {
        let failure = LibraryError::Storage("disk full".to_owned());
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default().refusing_additions_with(failure.clone());
        let mut queue = requested(&downloader);

        let added = download_next(&mut queue, &mut downloader, &mut library);

        assert_eq!(added, None);
        assert_eq!(
            only_state(&queue),
            DownloadState::Failed(ApplicationError::Library(failure))
        );
    }

    #[test]
    fn cancelling_a_paused_download_deletes_what_it_left() {
        let mut downloader = downloader().with_partial_file(&remote_file(), 1_500);
        let mut queue = requested(&downloader);
        queue.pause(&key());

        cancel_download(&mut queue, &mut downloader, &key()).unwrap();

        assert_eq!(queue.downloads().count(), 0);
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 0);
    }

    #[test]
    fn cancelling_the_running_download_leaves_its_bytes_for_the_transfer_to_delete() {
        // The transfer writes these bytes on another thread: deleting them
        // here would race with it.
        let mut downloader = downloader().with_partial_file(&remote_file(), 1_500);
        let mut queue = requested(&downloader);
        queue.start_next();

        cancel_download(&mut queue, &mut downloader, &key()).unwrap();

        assert_eq!(queue.downloads().count(), 0);
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 1_500);
    }
}
