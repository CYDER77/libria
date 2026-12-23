//! The models the user asked to download, and the order they come in: one
//! at a time, first asked first downloaded, each with all its files (one
//! GGUF file, or the files of a safetensors model). Each one is queued,
//! downloading, paused or failed until it ends, complete or cancelled.
//!
//! [`DownloadQueue`] only keeps the books (what waits, what is being
//! downloaded, how far each has gone). It does no I/O and starts no
//! thread, so its rules are tested on their own. The use cases
//! `request_download`, `run_download`, `finish_download` and
//! `cancel_download` move a download through it, so that the transfer can
//! run on a thread of its own: only `run_download` touches the network.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use libria_domain::{DownloadProgress, RemotePackage, RepositoryId};

use crate::ApplicationError;

/// Names a download: the model's repository and the path of its main file
/// in it (see [`ModelPackage::name`](libria_domain::ModelPackage::name)).
/// The user downloads a model at most once at a time.
///
/// The fields are public because it is plain data: each one checks its
/// own rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadKey {
    /// The repository the model belongs to.
    pub repository: RepositoryId,
    /// The path of the model's main file inside its repository.
    pub file_name: String,
}

impl DownloadKey {
    /// The key of `package`.
    pub fn of(package: &RemotePackage) -> Self {
        Self {
            repository: package.repository.clone(),
            file_name: package.package.name().to_owned(),
        }
    }
}

/// Where a download stands, for the screen to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadState {
    /// It waits for the download before it to end.
    Queued,
    /// Its bytes are arriving.
    Downloading,
    /// The user paused it: what arrived is kept on disk until it is
    /// resumed or cancelled.
    Paused,
    /// It stopped on an error. What arrived is kept on disk, except a file
    /// that turned out damaged; resuming it tries again. Unless the model
    /// cannot be run ([`ApplicationError::Unusable`]): nothing is kept then,
    /// and it is only there to say why, until the user removes it.
    Failed(ApplicationError),
}

impl DownloadState {
    /// Whether the download was stopped for good, its model being one that
    /// LibrIA cannot run: trying again would end the same way.
    pub fn is_refused(&self) -> bool {
        matches!(self, Self::Failed(ApplicationError::Unusable(_)))
    }
}

/// One download the user asked for, as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    package: RemotePackage,
    licence: Option<String>,
    state: DownloadState,
    progress: DownloadProgress,
}

impl Download {
    /// The model being downloaded: its repository and its files.
    pub fn package(&self) -> &RemotePackage {
        &self.package
    }

    /// The licence its repository declared, as the user accepted it.
    pub fn licence(&self) -> Option<&str> {
        self.licence.as_deref()
    }

    /// Where it stands.
    pub fn state(&self) -> &DownloadState {
        &self.state
    }

    /// The bytes on disk so far, out of the size of all the model's files,
    /// as last reported.
    pub fn progress(&self) -> DownloadProgress {
        self.progress
    }
}

/// Names one request for a download, from the moment it is queued until
/// it ends: a file cancelled then asked again is a new request, so the
/// end of the old one never touches the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadId(u64);

/// Asks a running download to stop, to be paused or cancelled. Clones
/// share one signal, so the queue can raise it on one thread while the
/// transfer checks it on another.
#[derive(Debug, Clone, Default)]
pub(crate) struct DownloadSignal(
    // 0 when nothing is asked, then `PAUSE` or `CANCEL`.
    Arc<AtomicU8>,
);

/// How a running download was asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// Stop and keep what arrived.
    Pause,
    /// Stop and delete what arrived.
    Cancel,
}

const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

impl DownloadSignal {
    /// Asks the download to stop and keep what arrived, unless it was asked
    /// to be cancelled already.
    fn pause(&self) {
        // Only from "nothing asked": a cancel is never turned into a pause.
        let _ = self
            .0
            .compare_exchange(0, PAUSE, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Asks the download to stop and delete what arrived.
    fn cancel(&self) {
        self.0.store(CANCEL, Ordering::SeqCst);
    }

    /// How the download was asked to stop, if it was.
    pub(crate) fn stop(&self) -> Option<Stop> {
        match self.0.load(Ordering::SeqCst) {
            PAUSE => Some(Stop::Pause),
            CANCEL => Some(Stop::Cancel),
            _ => None,
        }
    }
}

/// A download whose turn has come: what to fetch, and the signal that
/// stops it. Made by [`DownloadQueue::start_next`], to be run by
/// `run_download` wherever the downloader lives.
#[derive(Debug)]
pub struct DownloadJob {
    pub(crate) id: DownloadId,
    pub(crate) package: RemotePackage,
    pub(crate) licence: Option<String>,
    pub(crate) signal: DownloadSignal,
}

impl DownloadJob {
    /// Names the request, to report its progress with.
    pub fn id(&self) -> DownloadId {
        self.id
    }
}

/// A download that has stopped, on its way to be recorded by
/// `finish_download`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedDownload {
    pub(crate) id: DownloadId,
    pub(crate) package: RemotePackage,
    pub(crate) licence: Option<String>,
    pub(crate) ended: Result<Ended, ApplicationError>,
}

impl FinishedDownload {
    /// Why it failed, if it did.
    pub fn error(&self) -> Option<&ApplicationError> {
        self.ended.as_ref().err()
    }
}

/// How a download that did not fail stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ended {
    /// Every byte of every file is on disk and checked; the model is at
    /// this path: its GGUF file, or its safetensors folder.
    Complete(PathBuf),
    /// Paused: what arrived is kept.
    Paused,
    /// Cancelled: what arrived was deleted.
    Cancelled,
}

/// The downloads asked for and not ended yet, in the order they were
/// asked, of which one at a time is downloaded.
///
/// A change of any download (its state or its progress) is noted, for the
/// caller to learn with [`DownloadQueue::take_changed`] and show the list
/// again; a download asked for or leaving the list is also noted apart,
/// for the caller to learn with [`DownloadQueue::take_requests_changed`]
/// and keep the list for the app's next start.
#[derive(Debug, Default)]
pub struct DownloadQueue {
    entries: Vec<Entry>,
    running: Option<Running>,
    next_id: u64,
    changed: bool,
    requests_changed: bool,
}

#[derive(Debug)]
struct Entry {
    id: DownloadId,
    download: Download,
}

/// The download whose bytes are arriving.
#[derive(Debug)]
struct Running {
    id: DownloadId,
    signal: DownloadSignal,
}

impl DownloadQueue {
    /// An empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every download not ended yet, in the order they were asked.
    pub fn downloads(&self) -> impl Iterator<Item = &Download> {
        self.entries.iter().map(|entry| &entry.download)
    }

    /// Whether anything changed since the last call.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Whether a download was asked for, or left the list, since the last
    /// call: what the user asked has changed, not just how far it went.
    pub(crate) fn take_requests_changed(&mut self) -> bool {
        std::mem::take(&mut self.requests_changed)
    }

    /// Whether a download's bytes are arriving: from its start until it
    /// stops, even once asked to stop.
    pub fn is_downloading(&self) -> bool {
        self.running.is_some()
    }

    /// Pauses the download of `key`: one that waits will not start, and
    /// the one whose bytes are arriving is asked to stop, keeping them.
    /// Does nothing to a download paused or failed, or not asked for.
    pub fn pause(&mut self, key: &DownloadKey) {
        let Some(index) = self.index_of(key) else {
            return;
        };
        let entry = &mut self.entries[index];
        if !matches!(
            entry.download.state,
            DownloadState::Queued | DownloadState::Downloading
        ) {
            return;
        }
        entry.download.state = DownloadState::Paused;
        if let Some(running) = self
            .running
            .as_ref()
            .filter(|running| running.id == entry.id)
        {
            running.signal.pause();
        }
        self.changed = true;
    }

    /// Queues the paused or failed download of `key` again; it continues
    /// from what arrived before. Does nothing to one queued or
    /// downloading, nor to one whose model cannot be run.
    pub fn resume(&mut self, key: &DownloadKey) {
        if let Some(index) = self.index_of(key) {
            let download = &mut self.entries[index].download;
            if matches!(
                download.state,
                DownloadState::Paused | DownloadState::Failed(_)
            ) && !download.state.is_refused()
            {
                download.state = DownloadState::Queued;
                self.changed = true;
            }
        }
    }

    /// Takes the next queued download, in the order they were asked,
    /// unless one is downloading.
    pub fn start_next(&mut self) -> Option<DownloadJob> {
        if self.running.is_some() {
            return None;
        }
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.download.state == DownloadState::Queued)?;
        entry.download.state = DownloadState::Downloading;
        let signal = DownloadSignal::default();
        self.running = Some(Running {
            id: entry.id,
            signal: signal.clone(),
        });
        self.changed = true;
        Some(DownloadJob {
            id: entry.id,
            package: entry.download.package.clone(),
            licence: entry.download.licence.clone(),
            signal,
        })
    }

    /// Notes how far the download `id` has gone. Ignored once it has
    /// ended.
    pub fn report_progress(&mut self, id: DownloadId, progress: DownloadProgress) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.download.progress = progress;
            self.changed = true;
        }
    }

    /// Queues the download of `package`, of a repository published under
    /// `licence`, of which earlier downloads left `partial_bytes` on disk;
    /// or resumes it when it is paused or failed. A model queued or
    /// downloading already is not asked twice.
    pub(crate) fn request(
        &mut self,
        package: RemotePackage,
        licence: Option<String>,
        partial_bytes: u64,
    ) {
        let key = DownloadKey::of(&package);
        if self.index_of(&key).is_some() {
            self.resume(&key);
            return;
        }
        self.push(package, licence, partial_bytes, DownloadState::Queued);
        self.requests_changed = true;
    }

    /// Adds, paused, the download of `package` that an earlier run of the
    /// app left unfinished, with `partial_bytes` on disk: it waits for the
    /// user to resume it. What the user asked has not changed.
    pub(crate) fn restore(
        &mut self,
        package: RemotePackage,
        licence: Option<String>,
        partial_bytes: u64,
    ) {
        if self.index_of(&DownloadKey::of(&package)).is_none() {
            self.push(package, licence, partial_bytes, DownloadState::Paused);
        }
    }

    /// Adds the download of `package` at the end of the list, in `state`.
    fn push(
        &mut self,
        package: RemotePackage,
        licence: Option<String>,
        partial_bytes: u64,
        state: DownloadState,
    ) {
        let total = package.package.size_bytes();
        // More bytes on disk than the file has cannot be continued from:
        // the download starts again.
        let progress = DownloadProgress::new(partial_bytes, total)
            .unwrap_or_else(|_| DownloadProgress::none(total));
        let id = DownloadId(self.next_id);
        self.next_id += 1;
        self.entries.push(Entry {
            id,
            download: Download {
                package,
                licence,
                state,
                progress,
            },
        });
        self.changed = true;
    }

    /// Withdraws the download of `key`. The one whose bytes are arriving
    /// is asked to stop and delete them, and `None` is returned; any other
    /// is withdrawn at once, and its model returned, for the caller to
    /// delete what an earlier attempt left of its files.
    pub(crate) fn cancel(&mut self, key: &DownloadKey) -> Option<RemotePackage> {
        let index = self.index_of(key)?;
        let entry = self.entries.remove(index);
        self.changed = true;
        self.requests_changed = true;
        match self
            .running
            .as_ref()
            .filter(|running| running.id == entry.id)
        {
            Some(running) => {
                running.signal.cancel();
                None
            }
            None => Some(entry.download.package),
        }
    }

    /// Whether the download `id` has left the list: the user cancelled
    /// it, perhaps once its transfer had stopped looking at its signal.
    pub(crate) fn is_withdrawn(&self, id: DownloadId) -> bool {
        self.entries.iter().all(|entry| entry.id != id)
    }

    /// Notes that the transfer of the download `id` stopped without saying
    /// how it ended, as when it panics: the download fails with
    /// [`ApplicationError::TransferStopped`], keeping what arrived, and the
    /// next one may start.
    pub fn transfer_stopped(&mut self, id: DownloadId) {
        self.finish(id, &Err(ApplicationError::TransferStopped));
    }

    /// Notes that the download `id` has stopped, as `ended` says (`Err`
    /// for a failure). A complete or cancelled download leaves the queue;
    /// a paused one stays paused, unless resumed meanwhile; a failed one
    /// shows its error. One whose model cannot be run has nothing on disk
    /// any more, and is not to be kept for the app's next start.
    pub(crate) fn finish(&mut self, id: DownloadId, ended: &Result<Ended, ApplicationError>) {
        if self
            .running
            .as_ref()
            .is_some_and(|running| running.id == id)
        {
            self.running = None;
            self.changed = true;
        }
        let Some(index) = self.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        let download = &mut self.entries[index].download;
        match ended {
            Ok(Ended::Complete(_) | Ended::Cancelled) => {
                self.entries.remove(index);
                self.requests_changed = true;
            }
            // Queued again when resumed before the pause took effect.
            Ok(Ended::Paused) => {
                if download.state == DownloadState::Downloading {
                    download.state = DownloadState::Paused;
                }
            }
            Err(error) => {
                download.state = DownloadState::Failed(error.clone());
                if download.state.is_refused() {
                    download.progress = DownloadProgress::none(download.progress.total_bytes());
                    self.requests_changed = true;
                }
            }
        }
        self.changed = true;
    }

    /// Where the download of `key` stands in the list, if it was asked for.
    fn index_of(&self, key: &DownloadKey) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| DownloadKey::of(&entry.download.package) == *key)
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{GitBlobSha1, ModelFile, ModelFormat, ModelPackage, Sha256};

    use super::*;
    use crate::ports::DownloadError;

    use DownloadState::{Downloading, Failed, Paused, Queued};

    /// The GGUF file `name`, of 4,000 bytes.
    fn file(name: &str) -> RemotePackage {
        let file =
            ModelFile::new(name, 4_000, Sha256::from_hex(&"ab".repeat(32)).unwrap()).unwrap();
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
        }
    }

    /// A safetensors model of two files: 6,000 bytes of weights and a
    /// 500-byte configuration.
    fn safetensors() -> RemotePackage {
        let files = vec![
            ModelFile::new(
                "model.safetensors",
                6_000,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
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

    fn key(name: &str) -> DownloadKey {
        DownloadKey::of(&file(name))
    }

    /// A queue where each of `names` was asked for, in this order, with
    /// nothing on disk.
    fn queue_with(names: &[&str]) -> DownloadQueue {
        let mut queue = DownloadQueue::new();
        for name in names {
            queue.request(file(name), Some("apache-2.0".to_owned()), 0);
        }
        queue
    }

    /// Each download's file name and state, in the queue's order.
    fn states(queue: &DownloadQueue) -> Vec<(String, DownloadState)> {
        queue
            .downloads()
            .map(|download| {
                (
                    download.package().package.name().to_owned(),
                    download.state().clone(),
                )
            })
            .collect()
    }

    fn state(name: &str, state: DownloadState) -> (String, DownloadState) {
        (name.to_owned(), state)
    }

    fn progress(downloaded: u64) -> DownloadProgress {
        DownloadProgress::new(downloaded, 4_000).unwrap()
    }

    fn started_name(job: Option<DownloadJob>) -> Option<String> {
        job.map(|job| job.package.package.name().to_owned())
    }

    #[test]
    fn a_requested_download_waits_with_its_licence_and_the_bytes_already_on_disk() {
        let mut queue = DownloadQueue::new();

        queue.request(file("a.gguf"), Some("apache-2.0".to_owned()), 1_500);

        let download = queue.downloads().next().unwrap();
        assert_eq!(download.state(), &Queued);
        assert_eq!(download.licence(), Some("apache-2.0"));
        assert_eq!(download.progress(), progress(1_500));
        assert!(!queue.is_downloading());
    }

    #[test]
    fn a_model_of_several_files_is_one_download_counting_all_their_bytes() {
        let mut queue = DownloadQueue::new();

        queue.request(safetensors(), None, 2_500);

        let download = queue.downloads().next().unwrap();
        assert_eq!(
            download.progress(),
            DownloadProgress::new(2_500, 6_500).unwrap()
        );
        assert_eq!(
            DownloadKey::of(&safetensors()).file_name,
            "model.safetensors"
        );
        let job = queue.start_next().unwrap();
        assert_eq!(job.package, safetensors());
    }

    #[test]
    fn downloads_start_one_at_a_time_in_the_order_asked() {
        let mut queue = queue_with(&["a.gguf", "b.gguf"]);

        let first = queue.start_next().unwrap();
        let none_while_running = queue.start_next();
        assert_eq!(
            states(&queue),
            [state("a.gguf", Downloading), state("b.gguf", Queued)]
        );
        queue.finish(first.id(), &Ok(Ended::Complete(PathBuf::from("/a"))));
        let second = queue.start_next();

        assert!(none_while_running.is_none());
        assert_eq!(started_name(second).as_deref(), Some("b.gguf"));
        assert_eq!(states(&queue), [state("b.gguf", Downloading)]);
    }

    #[test]
    fn a_transfer_that_stopped_unexpectedly_fails_its_download_and_lets_the_next_start() {
        let mut queue = queue_with(&["a.gguf", "b.gguf"]);
        let job = queue.start_next().unwrap();

        queue.transfer_stopped(job.id());

        assert_eq!(
            states(&queue),
            [
                state("a.gguf", Failed(ApplicationError::TransferStopped)),
                state("b.gguf", Queued)
            ]
        );
        assert_eq!(started_name(queue.start_next()).as_deref(), Some("b.gguf"));
    }

    #[test]
    fn the_requests_change_when_a_download_is_asked_for_or_leaves_not_as_it_goes() {
        let mut queue = queue_with(&["a.gguf", "b.gguf", "c.gguf"]);
        let asked = queue.take_requests_changed();
        let job = queue.start_next().unwrap();
        queue.report_progress(job.id(), progress(1_000));
        queue.pause(&key("a.gguf"));
        queue.finish(job.id(), &Ok(Ended::Paused));
        queue.resume(&key("a.gguf"));
        let going_on = queue.take_requests_changed();

        queue.cancel(&key("b.gguf"));
        let cancelled = queue.take_requests_changed();
        let job = queue.start_next().unwrap();
        queue.finish(job.id(), &Ok(Ended::Complete(PathBuf::from("/a"))));
        let completed = queue.take_requests_changed();

        assert_eq!(
            (asked, going_on, cancelled, completed),
            (true, false, true, true)
        );
        assert!(!queue.take_requests_changed(), "taken");
    }

    #[test]
    fn a_restored_download_is_paused_with_the_bytes_on_disk_and_changes_no_request() {
        let mut queue = DownloadQueue::new();

        queue.restore(file("a.gguf"), Some("apache-2.0".to_owned()), 1_500);
        queue.restore(file("b.gguf"), None, 0);

        assert_eq!(
            states(&queue),
            [state("a.gguf", Paused), state("b.gguf", Paused)]
        );
        let first = queue.downloads().next().unwrap();
        assert_eq!(first.progress(), progress(1_500));
        assert_eq!(first.licence(), Some("apache-2.0"));
        assert!(queue.start_next().is_none(), "nothing starts by itself");
        assert!(!queue.take_requests_changed());
    }

    #[test]
    fn a_file_queued_or_downloading_already_is_not_asked_twice() {
        let mut queue = queue_with(&["a.gguf", "b.gguf"]);
        queue.start_next();

        queue.request(file("a.gguf"), None, 0);
        queue.request(file("b.gguf"), None, 0);

        assert_eq!(
            states(&queue),
            [state("a.gguf", Downloading), state("b.gguf", Queued)]
        );
    }

    #[test]
    fn a_paused_download_waiting_its_turn_does_not_start() {
        let mut queue = queue_with(&["a.gguf", "b.gguf"]);

        queue.pause(&key("a.gguf"));

        assert_eq!(started_name(queue.start_next()).as_deref(), Some("b.gguf"));
        assert_eq!(
            states(&queue),
            [state("a.gguf", Paused), state("b.gguf", Downloading)]
        );
    }

    #[test]
    fn pausing_the_running_download_asks_it_to_stop_and_keep_its_bytes() {
        let mut queue = queue_with(&["a.gguf"]);
        let job = queue.start_next().unwrap();

        queue.pause(&key("a.gguf"));

        assert_eq!(job.signal.stop(), Some(Stop::Pause));
        assert_eq!(states(&queue), [state("a.gguf", Paused)]);
        assert!(queue.is_downloading(), "running until it stops");
        queue.finish(job.id(), &Ok(Ended::Paused));
        assert!(!queue.is_downloading());
        assert_eq!(states(&queue), [state("a.gguf", Paused)]);
    }

    #[test]
    fn a_paused_or_failed_download_is_queued_again_when_resumed_or_asked_again() {
        let mut queue = queue_with(&["a.gguf", "b.gguf"]);
        queue.pause(&key("a.gguf"));
        let job = queue.start_next().unwrap();
        let failure = ApplicationError::Download(DownloadError::Offline);
        queue.finish(job.id(), &Err(failure.clone()));
        assert_eq!(
            states(&queue),
            [state("a.gguf", Paused), state("b.gguf", Failed(failure))]
        );

        queue.resume(&key("a.gguf"));
        queue.request(file("b.gguf"), None, 0);

        assert_eq!(
            states(&queue),
            [state("a.gguf", Queued), state("b.gguf", Queued)]
        );
    }

    #[test]
    fn resuming_a_download_queued_or_downloading_changes_nothing() {
        let mut queue = queue_with(&["a.gguf", "b.gguf"]);
        let job = queue.start_next().unwrap();

        queue.resume(&key("a.gguf"));
        queue.resume(&key("b.gguf"));

        assert_eq!(job.signal.stop(), None);
        assert_eq!(
            states(&queue),
            [state("a.gguf", Downloading), state("b.gguf", Queued)]
        );
    }

    #[test]
    fn a_download_resumed_before_its_pause_took_effect_starts_again_once_stopped() {
        let mut queue = queue_with(&["a.gguf"]);
        let job = queue.start_next().unwrap();
        queue.pause(&key("a.gguf"));

        queue.resume(&key("a.gguf"));
        let none_while_stopping = queue.start_next();
        queue.finish(job.id(), &Ok(Ended::Paused));

        assert!(none_while_stopping.is_none());
        assert_eq!(states(&queue), [state("a.gguf", Queued)]);
        assert_eq!(started_name(queue.start_next()).as_deref(), Some("a.gguf"));
    }

    #[test]
    fn cancelling_a_download_not_running_withdraws_it_and_gives_its_file() {
        let mut queue = queue_with(&["a.gguf", "b.gguf", "c.gguf"]);
        queue.start_next();
        queue.pause(&key("c.gguf"));

        let queued = queue.cancel(&key("b.gguf"));
        let paused = queue.cancel(&key("c.gguf"));

        assert_eq!(queued, Some(file("b.gguf")));
        assert_eq!(paused, Some(file("c.gguf")));
        assert_eq!(states(&queue), [state("a.gguf", Downloading)]);
    }

    #[test]
    fn cancelling_the_running_download_asks_it_to_stop_and_withdraws_it() {
        let mut queue = queue_with(&["a.gguf", "b.gguf"]);
        let job = queue.start_next().unwrap();

        let to_delete = queue.cancel(&key("a.gguf"));

        assert_eq!(to_delete, None, "the transfer deletes its own bytes");
        assert_eq!(job.signal.stop(), Some(Stop::Cancel));
        assert_eq!(states(&queue), [state("b.gguf", Queued)]);
        assert!(queue.start_next().is_none(), "still stopping");
        queue.finish(job.id(), &Ok(Ended::Cancelled));
        assert_eq!(started_name(queue.start_next()).as_deref(), Some("b.gguf"));
    }

    #[test]
    fn a_cancel_is_never_turned_into_a_pause() {
        let mut queue = queue_with(&["a.gguf"]);
        let job = queue.start_next().unwrap();

        queue.cancel(&key("a.gguf"));
        queue.request(file("a.gguf"), None, 0);
        queue.pause(&key("a.gguf"));

        assert_eq!(job.signal.stop(), Some(Stop::Cancel));
    }

    #[test]
    fn cancelling_a_download_not_asked_for_does_nothing() {
        let mut queue = queue_with(&["a.gguf"]);

        assert_eq!(queue.cancel(&key("z.gguf")), None);
        assert_eq!(states(&queue), [state("a.gguf", Queued)]);
    }

    #[test]
    fn the_progress_reported_is_kept_while_running_paused_or_failed() {
        let mut queue = queue_with(&["a.gguf"]);
        let job = queue.start_next().unwrap();

        queue.report_progress(job.id(), progress(1_000));
        let running = queue.downloads().next().unwrap().progress();
        queue.report_progress(job.id(), progress(2_500));
        queue.pause(&key("a.gguf"));
        queue.finish(job.id(), &Ok(Ended::Paused));

        assert_eq!(running, progress(1_000));
        assert_eq!(
            queue.downloads().next().unwrap().progress(),
            progress(2_500)
        );
    }

    #[test]
    fn the_end_of_a_cancelled_download_never_touches_the_same_file_asked_again() {
        let mut queue = queue_with(&["a.gguf"]);
        let old = queue.start_next().unwrap();
        queue.cancel(&key("a.gguf"));
        queue.request(file("a.gguf"), None, 0);

        queue.report_progress(old.id(), progress(3_000));
        queue.finish(old.id(), &Ok(Ended::Cancelled));

        assert_eq!(states(&queue), [state("a.gguf", Queued)]);
        assert_eq!(queue.downloads().next().unwrap().progress(), progress(0));
        assert_eq!(started_name(queue.start_next()).as_deref(), Some("a.gguf"));
    }

    #[test]
    fn every_change_is_noted_until_taken() {
        let mut queue = DownloadQueue::new();
        assert!(!queue.take_changed());

        queue.request(file("a.gguf"), None, 0);
        assert!(queue.take_changed());
        assert!(!queue.take_changed());

        let job = queue.start_next().unwrap();
        assert!(queue.take_changed());
        queue.report_progress(job.id(), progress(1_000));
        assert!(queue.take_changed());
        queue.pause(&key("a.gguf"));
        assert!(queue.take_changed());
        queue.finish(job.id(), &Ok(Ended::Paused));
        queue.take_changed();
        queue.resume(&key("a.gguf"));
        assert!(queue.take_changed());
        queue.cancel(&key("a.gguf"));
        assert!(queue.take_changed());
    }

    #[test]
    fn asking_for_nothing_new_notes_no_change() {
        let mut queue = queue_with(&["a.gguf"]);
        queue.take_changed();

        queue.request(file("a.gguf"), None, 0);
        queue.resume(&key("a.gguf"));
        queue.cancel(&key("z.gguf"));
        queue.pause(&key("z.gguf"));

        assert!(!queue.take_changed());
    }
}
