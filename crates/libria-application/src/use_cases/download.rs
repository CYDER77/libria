//! The four steps of a model download, so that the transfer can run on a
//! thread of its own: [`request_download`] queues it,
//! [`DownloadQueue::start_next`] hands it out, [`run_download`] (the only
//! step that touches the network) fetches and checks it, and
//! [`finish_download`] records it. [`cancel_download`] withdraws one.
//!
//! A model is downloaded as one unit, all its files or none: one GGUF
//! file, the parts of a split one, or the files of a safetensors model,
//! fetched one after the other.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use libria_domain::{
    Candidate, DownloadProgress, FileHeader, LocalModel, ModelFormat, Reason, RemoteFile,
    RemotePackage, Verdict,
};

use super::judge_repository::FileJudge;
use crate::ApplicationError;
use crate::downloads::{DownloadJob, DownloadKey, DownloadQueue, Ended, FinishedDownload, Stop};
use crate::ports::{
    Clock, DownloadError, DownloadListener, DownloadOutcome, DownloadedFile, ModelDownloader,
    ModelLibrary,
};

/// Use case: the user asks to download the model `package`, from a
/// repository published under `licence` (as the catalogue's search gave
/// it), once they have accepted it. The download waits its turn in
/// `queue`, counting the bytes earlier downloads left on disk, which it
/// continues from. A download paused or failed is queued again.
pub fn request_download(
    queue: &mut DownloadQueue,
    downloader: &dyn ModelDownloader,
    package: RemotePackage,
    licence: Option<String>,
) {
    let on_disk = bytes_on_disk(downloader, &package);
    queue.request(package, licence, on_disk);
}

/// The bytes of all the files of `package` that earlier downloads left on
/// disk. A file that cannot be measured counts as none: the download
/// itself will say what is wrong.
pub(crate) fn bytes_on_disk(downloader: &dyn ModelDownloader, package: &RemotePackage) -> u64 {
    package
        .files()
        .map(|file| downloader.bytes_on_disk(&file).unwrap_or(0))
        .sum()
}

/// Use case, the transfer: fetches each file of the job's model in turn,
/// continuing after the bytes already on disk, and hands the progress of
/// the whole model to `on_progress` as the bytes arrive. Touches nothing
/// but the downloader, so it can run on a thread of its own.
///
/// - It is refused with [`ApplicationError::NotEnoughDiskSpace`], before
///   anything is downloaded, when the disk cannot hold the bytes still
///   missing, of every file.
/// - Paused, it keeps what arrived; cancelled, it deletes every file of
///   the model. It stops after the piece being written once asked, and
///   does not start when asked before.
/// - A GGUF file is judged by `judge` as soon as its header has arrived:
///   when it cannot be run, the download stops there and every file of the
///   model is deleted ([`ApplicationError::Unusable`]). Of a split model,
///   the start of every part comes first, up to its header: each holds
///   weights of its own, and the last may come after a hundred gigabytes.
/// - Cut by a failure, it keeps what arrived, which the next attempt
///   continues.
/// - Each file, once complete, has its checksum compared with the
///   catalogue's: when they differ that file is deleted and the download
///   stops ([`ApplicationError::ChecksumMismatch`]); the files before it,
///   checked, are kept.
pub fn run_download(
    downloader: &mut dyn ModelDownloader,
    judge: &FileJudge<'_>,
    job: DownloadJob,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> FinishedDownload {
    let ended = transfer(downloader, judge, &job, on_progress);
    FinishedDownload {
        id: job.id,
        package: job.package,
        licence: job.licence,
        ended,
    }
}

/// Fetches and checks the job's files, unless it was stopped before its
/// turn came; deletes what arrived when it is cancelled.
fn transfer(
    downloader: &mut dyn ModelDownloader,
    judge: &FileJudge<'_>,
    job: &DownloadJob,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<Ended, ApplicationError> {
    let fetched = match job.signal.stop() {
        Some(_) => Ok(None),
        None => fetch(downloader, judge, job, on_progress),
    };
    // Cancelled while it failed: what the user asked for wins.
    if job.signal.stop() == Some(Stop::Cancel) {
        discard_all(downloader, &job.package)?;
        return Ok(Ended::Cancelled);
    }
    match fetched? {
        None => Ok(Ended::Paused),
        Some(path) => Ok(Ended::Complete(path)),
    }
}

/// Downloads every file of the job's model, once the disk is known to
/// hold them, stopping as soon as its signal is raised. Gives where the
/// model is once every file is complete and checked, or `None` when it
/// was stopped.
fn fetch(
    downloader: &mut dyn ModelDownloader,
    judge: &FileJudge<'_>,
    job: &DownloadJob,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<Option<PathBuf>, ApplicationError> {
    check_disk_space(downloader, &job.package)?;
    let files: Vec<RemoteFile> = job.package.files().collect();
    let on_disk: Result<Vec<u64>, DownloadError> = files
        .iter()
        .map(|file| downloader.bytes_on_disk(file))
        .collect();
    let mut watch = FileWatch {
        job,
        judge,
        on_progress,
        on_disk: on_disk?,
        file: 0,
        file_bytes: 0,
        until: Until::Header,
        refusal: None,
    };
    if job.package.package.is_split() {
        for (index, file) in files.iter().enumerate() {
            watch.follow(index, file, Until::Header);
            fetch_file(downloader, file, &mut watch)?;
            watch.arrived(downloader.bytes_on_disk(file)?);
            if job.signal.stop().is_some() {
                return Ok(None);
            }
        }
    }
    let mut main_path = None;
    for (index, file) in files.iter().enumerate() {
        watch.follow(index, file, Until::End);
        let Some(downloaded) = fetch_file(downloader, file, &mut watch)? else {
            return Ok(None);
        };
        if downloaded.checksum != *file.file.checksum() {
            downloader.discard(file)?;
            return Err(ApplicationError::ChecksumMismatch);
        }
        main_path.get_or_insert(downloaded.path);
    }
    // A package always holds a file, so the main one was downloaded.
    let main_path = main_path.ok_or(ApplicationError::TransferStopped)?;
    Ok(Some(model_path(job.package.package.format(), &main_path)))
}

/// Downloads `file`, one of the job's model, as `watch` follows it; gives
/// `None` when `watch` stopped it. Deletes every file of the model when the
/// header of this one shows that it cannot be run.
fn fetch_file(
    downloader: &mut dyn ModelDownloader,
    file: &RemoteFile,
    watch: &mut FileWatch<'_>,
) -> Result<Option<DownloadedFile>, ApplicationError> {
    let outcome = downloader.download(file, watch);
    if let Some(reason) = watch.refusal.take() {
        discard_all(downloader, &watch.job.package)?;
        return Err(ApplicationError::Unusable(reason));
    }
    match outcome? {
        DownloadOutcome::Cancelled => Ok(None),
        DownloadOutcome::Complete(downloaded) => Ok(Some(downloaded)),
    }
}

/// Follows the files of a model as they arrive, one after the other:
/// reports the progress of the whole model, and stops a file when the user
/// asks, when its header shows it cannot be run, or when nothing more is
/// wanted of it.
struct FileWatch<'a> {
    job: &'a DownloadJob,
    judge: &'a FileJudge<'a>,
    on_progress: &'a mut dyn FnMut(DownloadProgress),
    /// The bytes on disk of each file of the model.
    on_disk: Vec<u64>,
    /// Which of them is arriving: 0 for the main file, whose header speaks
    /// for the whole model.
    file: usize,
    /// Its size.
    file_bytes: u64,
    /// How much of it is wanted.
    until: Until,
    /// Why it cannot be run, once its header has shown it.
    refusal: Option<Reason>,
}

/// How much of a file is wanted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    /// Its first bytes, up to the end of its header.
    Header,
    /// All of it.
    End,
}

impl FileWatch<'_> {
    /// Follows from now on `file`, the one numbered `index` of the model.
    fn follow(&mut self, index: usize, file: &RemoteFile, until: Until) {
        self.file = index;
        self.file_bytes = file.file.size_bytes();
        self.until = until;
    }

    /// Notes that the file it follows has `bytes` on disk.
    fn arrived(&mut self, bytes: u64) {
        if let Some(on_disk) = self.on_disk.get_mut(self.file) {
            *on_disk = bytes;
        }
    }
}

impl DownloadListener for FileWatch<'_> {
    fn on_progress(&mut self, progress: DownloadProgress) -> ControlFlow<()> {
        self.arrived(progress.downloaded_bytes());
        let total = self.job.package.package.size_bytes();
        // A file's progress never exceeds its size, so the sum never exceeds
        // the model's.
        if let Ok(whole) = DownloadProgress::new(self.on_disk.iter().sum(), total) {
            (self.on_progress)(whole);
        }
        match self.job.signal.stop() {
            Some(_) => ControlFlow::Break(()),
            None => ControlFlow::Continue(()),
        }
    }

    fn on_header(&mut self, header: &FileHeader) -> ControlFlow<()> {
        self.refusal = if self.file == 0 {
            let candidate = Candidate::of_package(&self.job.package.package);
            match self.judge.verdict(&candidate, header, self.file_bytes) {
                Verdict::Unusable(reason) => Some(reason),
                _ => None,
            }
        } else {
            self.judge.part_refusal(header, self.file_bytes)
        };
        if self.refusal.is_some() || self.until == Until::Header {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// Where a downloaded model is, from where its main file was written: the
/// file itself for GGUF, its folder for safetensors, whose files all sit
/// at its root.
fn model_path(format: ModelFormat, main_file: &Path) -> PathBuf {
    match (format, main_file.parent()) {
        (ModelFormat::Safetensors, Some(folder)) => folder.to_owned(),
        _ => main_file.to_owned(),
    }
}

/// Refuses a download when the disk cannot hold the bytes of the model's
/// files still missing.
fn check_disk_space(
    downloader: &dyn ModelDownloader,
    package: &RemotePackage,
) -> Result<(), ApplicationError> {
    let mut needed_bytes = 0;
    for file in package.files() {
        let already_on_disk = downloader.bytes_on_disk(&file)?;
        needed_bytes += file.file.size_bytes().saturating_sub(already_on_disk);
    }
    let available_bytes = downloader.available_space()?;
    if available_bytes < needed_bytes {
        return Err(ApplicationError::NotEnoughDiskSpace {
            needed_bytes,
            available_bytes,
        });
    }
    Ok(())
}

/// Deletes what is on disk of every file of `package`.
pub(crate) fn discard_all(
    downloader: &mut dyn ModelDownloader,
    package: &RemotePackage,
) -> Result<(), DownloadError> {
    package
        .files()
        .try_for_each(|file: RemoteFile| downloader.discard(&file))
}

/// Use case, last step: records how the download ended in `queue`. A
/// complete model enters the library with its licence, added at the time
/// the download ended, and is given back; it leaves the queue. A download
/// paused or failed stays in the queue, to be resumed; one stopped because
/// its model cannot be run stays there to say why, until it is removed.
///
/// A download the user cancelled after its transfer last looked at its
/// signal ended as if no cancel had come: paused, failed or even
/// complete. What the user asked for wins: what is on disk of its files
/// is deleted through `downloader`, and nothing enters the library. The
/// use case fails only when those files cannot be deleted.
pub fn finish_download(
    queue: &mut DownloadQueue,
    downloader: &mut dyn ModelDownloader,
    library: &mut dyn ModelLibrary,
    clock: &dyn Clock,
    finished: FinishedDownload,
) -> Result<Option<LocalModel>, ApplicationError> {
    if queue.is_withdrawn(finished.id) {
        // Noted first, so that the next download starts even when the
        // files cannot be deleted.
        queue.finish(finished.id, &Ok(Ended::Cancelled));
        discard_all(downloader, &finished.package)?;
        return Ok(None);
    }
    let FinishedDownload {
        id,
        package,
        licence,
        ended,
    } = finished;
    let (ended, added) = match ended {
        Ok(Ended::Complete(path)) => match add_to_library(library, clock, path, package, licence) {
            Ok(model) => (Ok(Ended::Complete(model.path().to_owned())), Some(model)),
            Err(error) => (Err(error), None),
        },
        other => (other, None),
    };
    queue.finish(id, &ended);
    Ok(added)
}

/// Records the complete download of `package`, at `path`, in the library.
fn add_to_library(
    library: &mut dyn ModelLibrary,
    clock: &dyn Clock,
    path: PathBuf,
    package: RemotePackage,
    licence: Option<String>,
) -> Result<LocalModel, ApplicationError> {
    let model = LocalModel::downloaded(path, package, licence, clock.now())?;
    library.add(&model)?;
    Ok(model)
}

/// Use case: the user cancels the download of `key`. It leaves the queue,
/// and what it left on disk of every file is deleted: at once when it is
/// not running, by [`run_download`] as it stops otherwise, or by
/// [`finish_download`] when the transfer had stopped looking already.
pub fn cancel_download(
    queue: &mut DownloadQueue,
    downloader: &mut dyn ModelDownloader,
    key: &DownloadKey,
) -> Result<(), ApplicationError> {
    if let Some(package) = queue.cancel(key) {
        discard_all(downloader, &package)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        CandidateForm, ConversationMemory, FileHeader, GitBlobSha1, HeaderFacts, ModelFile,
        ModelFormat, ModelPackage, RepositoryId, Sha256, Timestamp,
    };

    use super::*;
    use crate::downloads::DownloadState;
    use crate::fakes::{
        FakeClock, FakeDownloadList, FakeEngineDescription, FakeModelDownloader, FakeModelLibrary,
        FakeSystemMemory, gguf_abilities, gguf_chat_header,
    };
    use crate::ports::{DownloadError, DownloadList, LibraryError};
    use crate::use_cases::keep_downloads;

    /// The licence of the repository the model comes from.
    fn licence() -> Option<String> {
        Some("apache-2.0".to_owned())
    }

    /// When the downloads below end.
    fn clock() -> FakeClock {
        FakeClock::at(Timestamp::from_unix_millis(5_000))
    }

    /// A 4,000-byte GGUF file, which the downloaders below fetch 1,000
    /// bytes at a time.
    fn remote_file() -> RemotePackage {
        let file = ModelFile::new(
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            4_000,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap();
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
        }
    }

    /// A safetensors model of three files: 3,000 bytes of weights, then a
    /// 500-byte configuration and a 1,500-byte tokenizer kept in Git.
    fn safetensors() -> RemotePackage {
        let blob = |byte: u8| GitBlobSha1::from_hex(&format!("{byte:02x}").repeat(20)).unwrap();
        let files = vec![
            ModelFile::new(
                "model.safetensors",
                3_000,
                Sha256::from_hex(&"ef".repeat(32)).unwrap(),
            )
            .unwrap(),
            ModelFile::new("config.json", 500, blob(1)).unwrap(),
            ModelFile::new("tokenizer.json", 1_500, blob(2)).unwrap(),
        ];
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap(),
            package: ModelPackage::new(ModelFormat::Safetensors, files).unwrap(),
        }
    }

    /// A GGUF model split into three parts, of 500, 2,000 and 1,500 bytes,
    /// the first without weights.
    fn split() -> RemotePackage {
        let files = [500, 2_000, 1_500]
            .into_iter()
            .zip(1..)
            .map(|(size, part)| {
                ModelFile::new(
                    &format!("Q8_0/qwen-Q8_0-0000{part}-of-00003.gguf"),
                    size,
                    Sha256::from_hex(&format!("{part:02x}").repeat(32)).unwrap(),
                )
                .unwrap()
            })
            .collect();
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, files).unwrap(),
        }
    }

    /// The header of a later part of a split model, whose weights hold
    /// numbers of the types `tensor_types`.
    fn part_header(tensor_types: Vec<u32>) -> FileHeader {
        FileHeader::Read(HeaderFacts {
            form: CandidateForm::Incomplete,
            architecture: None,
            chat_template: None,
            tensor_types,
            ..gguf_chat_header()
        })
    }

    /// A downloader serving [`split`], whose last part has numbers of the
    /// types `last_types`.
    fn serving_split(last_types: Vec<u32>) -> FakeModelDownloader {
        let headers = [
            FileHeader::Read(gguf_chat_header()),
            part_header(gguf_chat_header().tensor_types),
            part_header(last_types),
        ];
        split()
            .files()
            .zip(headers)
            .fold(downloader(), |downloader, (file, header)| {
                downloader.serving_header(&file, header)
            })
    }

    /// The file of `package` named `name`.
    fn file_of(package: &RemotePackage, name: &str) -> RemoteFile {
        package
            .files()
            .find(|file| file.file.name() == name)
            .unwrap()
    }

    fn key() -> DownloadKey {
        DownloadKey::of(&remote_file())
    }

    fn downloader() -> FakeModelDownloader {
        FakeModelDownloader::default().in_steps_of(1_000)
    }

    /// A queue where the user asked for `package`.
    fn requested_package(
        downloader: &FakeModelDownloader,
        package: RemotePackage,
    ) -> DownloadQueue {
        let mut queue = DownloadQueue::new();
        request_download(&mut queue, downloader, package, licence());
        queue
    }

    /// A queue where the user asked for [`remote_file`].
    fn requested(downloader: &FakeModelDownloader) -> DownloadQueue {
        requested_package(downloader, remote_file())
    }

    /// Runs `job` for the engine of [`gguf_abilities`], on a machine of
    /// 10,000 bytes of memory.
    fn run(
        downloader: &mut FakeModelDownloader,
        job: DownloadJob,
        on_progress: &mut dyn FnMut(DownloadProgress),
    ) -> FinishedDownload {
        let judge = FileJudge {
            engine: &FakeEngineDescription::new(gguf_abilities()),
            memory: &FakeSystemMemory::with_available(10_000),
        };
        run_download(downloader, &judge, job, on_progress)
    }

    /// Starts the next download of `queue` and runs it; gives how it ended
    /// and the downloaded byte counts it reported.
    fn run_next(
        queue: &mut DownloadQueue,
        downloader: &mut FakeModelDownloader,
    ) -> (FinishedDownload, Vec<u64>) {
        let job = queue.start_next().unwrap();
        let mut reported = Vec::new();
        let finished = run(downloader, job, &mut |progress| {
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
        finish_download(queue, downloader, library, &clock(), finished).unwrap()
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

    /// The bytes `downloader` has on disk of each file of `package`.
    fn on_disk(downloader: &FakeModelDownloader, package: &RemotePackage) -> Vec<u64> {
        package
            .files()
            .map(|file| downloader.bytes_on_disk(&file).unwrap())
            .collect()
    }

    #[test]
    fn a_request_counts_the_bytes_an_earlier_download_left() {
        let downloader = downloader().with_partial_file(
            &file_of(&remote_file(), "qwen2.5-0.5b-instruct-q4_k_m.gguf"),
            1_500,
        );

        let queue = requested(&downloader);

        let download = queue.downloads().next().unwrap();
        assert_eq!(download.state(), &DownloadState::Queued);
        assert_eq!(download.progress().downloaded_bytes(), 1_500);
        assert_eq!(download.progress().total_bytes(), 4_000);
        assert_eq!(download.licence(), Some("apache-2.0"));
    }

    #[test]
    fn a_request_counts_every_file_of_the_model_complete_or_partial() {
        let package = safetensors();
        let downloader = downloader()
            .with_partial_file(&file_of(&package, "model.safetensors"), 3_000)
            .with_partial_file(&file_of(&package, "config.json"), 200);

        let queue = requested_package(&downloader, package);

        let progress = queue.downloads().next().unwrap().progress();
        assert_eq!(progress.downloaded_bytes(), 3_200);
        assert_eq!(progress.total_bytes(), 5_000);
    }

    #[test]
    fn a_complete_file_with_the_right_checksum_enters_the_library_and_leaves_the_queue() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);

        let added = download_next(&mut queue, &mut downloader, &mut library);

        let expected = LocalModel::downloaded(
            FakeModelDownloader::path_of(&file_of(
                &remote_file(),
                "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            )),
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
    fn a_safetensors_model_enters_the_library_as_its_folder_once_every_file_is_complete() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested_package(&downloader, safetensors());

        let added = download_next(&mut queue, &mut downloader, &mut library).unwrap();

        let weights = FakeModelDownloader::path_of(&file_of(&safetensors(), "model.safetensors"));
        assert_eq!(added.path(), weights.parent().unwrap());
        assert_eq!(added.format(), ModelFormat::Safetensors);
        assert_eq!(added.size_bytes(), 5_000);
        assert_eq!(on_disk(&downloader, &safetensors()), [3_000, 500, 1_500]);
        assert_eq!(library_models(&library), [added]);
    }

    #[test]
    fn a_split_model_enters_the_library_as_its_first_part_once_every_part_is_complete() {
        let mut downloader = serving_split(gguf_chat_header().tensor_types);
        let mut library = FakeModelLibrary::default();
        let mut queue = requested_package(&downloader, split());

        let added = download_next(&mut queue, &mut downloader, &mut library).unwrap();

        let first = file_of(&split(), "Q8_0/qwen-Q8_0-00001-of-00003.gguf");
        assert_eq!(added.path(), FakeModelDownloader::path_of(&first));
        assert_eq!(added.size_bytes(), 4_000);
        assert_eq!(on_disk(&downloader, &split()), [500, 2_000, 1_500]);
        assert_eq!(library_models(&library), [added]);
    }

    #[test]
    fn every_part_of_a_split_model_is_judged_before_its_weights_are_fetched() {
        let mut downloader = serving_split(vec![145]);
        let mut queue = requested_package(&downloader, split());

        let (finished, reported) = run_next(&mut queue, &mut downloader);

        assert_eq!(
            finished.error(),
            Some(&ApplicationError::Unusable(Reason::UnknownTensorType(
                "145".to_owned()
            )))
        );
        // Each part was asked for once, and stopped at its header.
        assert_eq!(downloader.download_calls().len(), 3);
        assert_eq!(reported, [] as [u64; 0]);
        assert_eq!(on_disk(&downloader, &split()), [0, 0, 0]);
    }

    #[test]
    fn the_progress_of_a_split_model_counts_the_start_of_every_part() {
        let mut downloader = serving_split(gguf_chat_header().tensor_types);
        let mut queue = requested_package(&downloader, split());

        let (_, reported) = run_next(&mut queue, &mut downloader);

        // The headers brought 500, 1,000 and 1,000 bytes.
        assert_eq!(reported, [2_500, 3_500, 4_000]);
    }

    #[test]
    fn a_split_model_paused_while_its_headers_arrive_goes_no_further() {
        let mut downloader = downloader();
        let mut queue = requested_package(&downloader, split());
        let job = queue.start_next().unwrap();

        let finished = run(&mut downloader, job, &mut |_| {
            queue.pause(&DownloadKey::of(&split()));
        });

        assert_eq!(finished.ended, Ok(Ended::Paused));
        assert_eq!(on_disk(&downloader, &split()), [500, 0, 0]);
    }

    #[test]
    fn the_progress_is_reported_as_the_bytes_arrive() {
        let mut downloader = downloader();
        let mut queue = requested(&downloader);

        let (_, reported) = run_next(&mut queue, &mut downloader);

        assert_eq!(reported, [1_000, 2_000, 3_000, 4_000]);
    }

    #[test]
    fn the_progress_of_a_model_of_several_files_counts_the_files_before() {
        let mut downloader = downloader();
        let mut queue = requested_package(&downloader, safetensors());

        let (_, reported) = run_next(&mut queue, &mut downloader);

        assert_eq!(reported, [1_000, 2_000, 3_000, 3_500, 4_500, 5_000]);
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
    fn a_disk_without_room_for_every_file_of_the_model_is_refused_before_downloading() {
        let package = safetensors();
        let mut downloader = downloader()
            .with_partial_file(&file_of(&package, "model.safetensors"), 3_000)
            .with_available_space(1_999);
        let mut queue = requested_package(&downloader, package);

        download_next(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
        );

        assert_eq!(
            only_state(&queue),
            DownloadState::Failed(ApplicationError::NotEnoughDiskSpace {
                needed_bytes: 2_000,
                available_bytes: 1_999,
            })
        );
        assert_eq!(downloader.download_calls(), []);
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
            .with_partial_file(
                &file_of(&remote_file(), "qwen2.5-0.5b-instruct-q4_k_m.gguf"),
                3_000,
            )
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
        let file = file_of(&remote_file(), "qwen2.5-0.5b-instruct-q4_k_m.gguf");
        let other = Sha256::from_hex(&"cd".repeat(32)).unwrap();
        let mut downloader = downloader().serving_content_with(&file, other);
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);

        let added = download_next(&mut queue, &mut downloader, &mut library);

        assert_eq!(added, None);
        assert_eq!(
            only_state(&queue),
            DownloadState::Failed(ApplicationError::ChecksumMismatch)
        );
        assert_eq!(downloader.bytes_on_disk(&file), Ok(0));
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_damaged_file_of_a_model_is_deleted_and_the_files_before_it_are_kept() {
        let package = safetensors();
        let config = file_of(&package, "config.json");
        let other = GitBlobSha1::from_hex(&"99".repeat(20)).unwrap();
        let mut downloader = downloader().serving_content_with(&config, other);
        let mut library = FakeModelLibrary::default();
        let mut queue = requested_package(&downloader, package.clone());

        let added = download_next(&mut queue, &mut downloader, &mut library);

        assert_eq!(added, None);
        assert_eq!(
            only_state(&queue),
            DownloadState::Failed(ApplicationError::ChecksumMismatch)
        );
        assert_eq!(on_disk(&downloader, &package), [3_000, 0, 0]);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_paused_download_keeps_its_bytes_and_stays_paused_with_its_progress() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        let id = job.id();

        let finished = run(&mut downloader, job, &mut |progress| {
            queue.report_progress(id, progress);
            if progress.downloaded_bytes() == 2_000 {
                queue.pause(&key());
            }
        });
        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut library,
            &clock(),
            finished,
        )
        .unwrap();

        assert_eq!(added, None);
        assert_eq!(only_state(&queue), DownloadState::Paused);
        let progress = queue.downloads().next().unwrap().progress();
        assert_eq!(progress.downloaded_bytes(), 2_000);
        assert_eq!(on_disk(&downloader, &remote_file()), [2_000]);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_paused_download_resumed_continues_from_its_bytes_into_the_library() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        let paused = run(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 2_000 {
                queue.pause(&key());
            }
        });
        finish_download(&mut queue, &mut downloader, &mut library, &clock(), paused).unwrap();

        queue.resume(&key());
        let (finished, reported) = run_next(&mut queue, &mut downloader);
        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut library,
            &clock(),
            finished,
        )
        .unwrap();

        assert_eq!(downloader.download_calls()[1].from_byte, 2_000);
        assert_eq!(reported, [3_000, 4_000]);
        assert!(added.is_some());
        assert_eq!(queue.downloads().count(), 0);
    }

    #[test]
    fn a_model_paused_on_a_later_file_resumes_there_after_checking_the_complete_ones() {
        let package = safetensors();
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested_package(&downloader, package.clone());
        let job = queue.start_next().unwrap();
        let paused = run(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 4_500 {
                queue.pause(&DownloadKey::of(&package));
            }
        });
        finish_download(&mut queue, &mut downloader, &mut library, &clock(), paused).unwrap();
        assert_eq!(on_disk(&downloader, &package), [3_000, 500, 1_000]);

        queue.resume(&DownloadKey::of(&package));
        let (finished, reported) = run_next(&mut queue, &mut downloader);
        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut library,
            &clock(),
            finished,
        )
        .unwrap();

        let resumed_from: Vec<u64> = downloader.download_calls()[3..]
            .iter()
            .map(|call| call.from_byte)
            .collect();
        assert_eq!(resumed_from, [3_000, 500, 1_000]);
        // Counting what each file had on disk: it never goes back.
        assert_eq!(reported, [4_500, 4_500, 5_000]);
        assert!(added.is_some());
    }

    #[test]
    fn a_cancelled_download_deletes_its_bytes_and_leaves_the_queue() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();

        let finished = run(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 2_000 {
                queue.cancel(&key());
            }
        });
        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut library,
            &clock(),
            finished,
        )
        .unwrap();

        assert_eq!(added, None);
        assert_eq!(queue.downloads().count(), 0);
        assert!(!queue.is_downloading());
        assert_eq!(on_disk(&downloader, &remote_file()), [0]);
        assert!(library_models(&library).is_empty());
    }

    #[test]
    fn a_cancelled_model_deletes_every_one_of_its_files() {
        let package = safetensors();
        let mut downloader = downloader();
        let mut queue = requested_package(&downloader, package.clone());
        let job = queue.start_next().unwrap();

        let finished = run(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 4_500 {
                queue.cancel(&DownloadKey::of(&package));
            }
        });
        finish_download(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
            &clock(),
            finished,
        )
        .unwrap();

        assert_eq!(on_disk(&downloader, &package), [0, 0, 0]);
    }

    #[test]
    fn a_download_stopped_before_its_turn_came_fetches_nothing() {
        let mut downloader = downloader().with_partial_file(
            &file_of(&remote_file(), "qwen2.5-0.5b-instruct-q4_k_m.gguf"),
            1_500,
        );
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        queue.pause(&key());

        let finished = run(&mut downloader, job, &mut |_| {});
        finish_download(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
            &clock(),
            finished,
        )
        .unwrap();

        assert_eq!(downloader.download_calls(), []);
        assert_eq!(only_state(&queue), DownloadState::Paused);
        assert_eq!(on_disk(&downloader, &remote_file()), [1_500]);
    }

    #[test]
    fn a_download_cancelled_before_its_turn_came_deletes_what_was_left() {
        let mut downloader = downloader().with_partial_file(
            &file_of(&remote_file(), "qwen2.5-0.5b-instruct-q4_k_m.gguf"),
            1_500,
        );
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        queue.cancel(&key());

        let finished = run(&mut downloader, job, &mut |_| {});
        finish_download(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
            &clock(),
            finished,
        )
        .unwrap();

        assert_eq!(downloader.download_calls(), []);
        assert_eq!(queue.downloads().count(), 0);
        assert_eq!(on_disk(&downloader, &remote_file()), [0]);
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
        assert_eq!(on_disk(&downloader, &remote_file()), [2_000]);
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
        finish_download(&mut queue, &mut downloader, &mut library, &clock(), failed).unwrap();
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
        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut library,
            &clock(),
            finished,
        )
        .unwrap();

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
        let package = safetensors();
        let mut downloader = downloader()
            .with_partial_file(&file_of(&package, "model.safetensors"), 3_000)
            .with_partial_file(&file_of(&package, "config.json"), 200);
        let mut queue = requested_package(&downloader, package.clone());
        queue.pause(&DownloadKey::of(&package));

        cancel_download(&mut queue, &mut downloader, &DownloadKey::of(&package)).unwrap();

        assert_eq!(queue.downloads().count(), 0);
        assert_eq!(on_disk(&downloader, &package), [0, 0, 0]);
    }

    #[test]
    fn cancelling_the_running_download_leaves_its_bytes_for_the_transfer_to_delete() {
        // The transfer writes these bytes on another thread: deleting them
        // here would race with it.
        let mut downloader = downloader().with_partial_file(
            &file_of(&remote_file(), "qwen2.5-0.5b-instruct-q4_k_m.gguf"),
            1_500,
        );
        let mut queue = requested(&downloader);
        queue.start_next();

        cancel_download(&mut queue, &mut downloader, &key()).unwrap();

        assert_eq!(queue.downloads().count(), 0);
        assert_eq!(on_disk(&downloader, &remote_file()), [1_500]);
    }

    // The three tests below cancel a download once its transfer has looked
    // at its signal for the last time, before its end is recorded: the
    // transfer ended as if no cancel had come.

    #[test]
    fn a_download_cancelled_once_its_transfer_paused_deletes_its_bytes() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        let paused = run(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 2_000 {
                queue.pause(&key());
            }
        });
        cancel_download(&mut queue, &mut downloader, &key()).unwrap();

        let added =
            finish_download(&mut queue, &mut downloader, &mut library, &clock(), paused).unwrap();

        assert_eq!(added, None);
        assert_eq!(queue.downloads().count(), 0);
        assert!(!queue.is_downloading());
        assert_eq!(on_disk(&downloader, &remote_file()), [0]);
    }

    #[test]
    fn a_download_cancelled_once_its_transfer_failed_deletes_its_bytes() {
        let failure = DownloadError::Network("connection reset".to_owned());
        let mut downloader = downloader().dropping_connection_at(2_000, failure);
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let (failed, _) = run_next(&mut queue, &mut downloader);
        cancel_download(&mut queue, &mut downloader, &key()).unwrap();

        let added =
            finish_download(&mut queue, &mut downloader, &mut library, &clock(), failed).unwrap();

        assert_eq!(added, None);
        assert_eq!(queue.downloads().count(), 0);
        assert_eq!(on_disk(&downloader, &remote_file()), [0]);
    }

    #[test]
    fn a_download_cancelled_once_its_transfer_completed_is_deleted_not_added() {
        let package = safetensors();
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested_package(&downloader, package.clone());
        let (complete, _) = run_next(&mut queue, &mut downloader);
        cancel_download(&mut queue, &mut downloader, &DownloadKey::of(&package)).unwrap();

        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut library,
            &clock(),
            complete,
        )
        .unwrap();

        assert_eq!(added, None);
        assert!(library_models(&library).is_empty());
        assert!(!queue.is_downloading());
        assert_eq!(on_disk(&downloader, &package), [0, 0, 0]);
    }

    #[test]
    fn a_withdrawn_download_whose_bytes_cannot_be_deleted_says_so() {
        let failure = DownloadError::Storage("read-only disk".to_owned());
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        let paused = run(&mut downloader, job, &mut |progress| {
            if progress.downloaded_bytes() == 2_000 {
                queue.pause(&key());
            }
        });
        cancel_download(&mut queue, &mut downloader, &key()).unwrap();
        let mut downloader = downloader.refusing_to_discard_with(failure.clone());

        let finished = finish_download(&mut queue, &mut downloader, &mut library, &clock(), paused);

        assert_eq!(finished, Err(ApplicationError::Download(failure)));
        assert_eq!(queue.downloads().count(), 0);
        assert!(!queue.is_downloading());
    }

    /// The GGUF file of [`remote_file`].
    fn gguf_file() -> RemoteFile {
        file_of(&remote_file(), "qwen2.5-0.5b-instruct-q4_k_m.gguf")
    }

    /// A header whose weights hold a type of numbers no engine knows.
    fn exotic_header() -> FileHeader {
        FileHeader::Read(HeaderFacts {
            tensor_types: vec![145],
            ..gguf_chat_header()
        })
    }

    fn unusable(reason: Reason) -> DownloadState {
        DownloadState::Failed(ApplicationError::Unusable(reason))
    }

    fn unknown_type() -> DownloadState {
        unusable(Reason::UnknownTensorType("145".to_owned()))
    }

    #[test]
    fn a_file_whose_header_shows_it_cannot_be_run_is_stopped_and_deleted() {
        let mut downloader = downloader().serving_header(&gguf_file(), exotic_header());
        let mut library = FakeModelLibrary::default();
        let mut queue = requested(&downloader);

        let (finished, reported) = run_next(&mut queue, &mut downloader);
        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut library,
            &clock(),
            finished,
        );

        assert_eq!(added, Ok(None));
        assert_eq!(only_state(&queue), unknown_type());
        assert!(
            reported.len() <= 1,
            "went on after its header: {reported:?}"
        );
        assert_eq!(on_disk(&downloader, &remote_file()), [0]);
        let progress = queue.downloads().next().unwrap().progress();
        assert_eq!(progress.downloaded_bytes(), 0);
        assert!(library_models(&library).is_empty());
        assert!(!queue.is_downloading());
    }

    #[test]
    fn a_file_that_is_no_gguf_file_is_stopped_as_damaged() {
        let mut downloader = downloader().serving_header(&gguf_file(), FileHeader::Damaged);
        let mut queue = requested(&downloader);

        download_next(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
        );

        assert_eq!(only_state(&queue), unusable(Reason::DamagedFile));
    }

    #[test]
    fn a_file_whose_header_proves_nothing_against_it_is_downloaded_whole() {
        let odd_template = HeaderFacts {
            // The engine takes too long to try it: nothing is proven.
            chat_template: Some(libria_domain::ChatTemplate::new("messages, slowly")),
            ..gguf_chat_header()
        };
        for header in [gguf_chat_header(), odd_template] {
            let mut downloader =
                downloader().serving_header(&gguf_file(), FileHeader::Read(header));
            let mut queue = requested(&downloader);

            let added = download_next(
                &mut queue,
                &mut downloader,
                &mut FakeModelLibrary::default(),
            );

            assert!(added.is_some());
        }
    }

    #[test]
    fn a_partial_file_whose_header_shows_it_cannot_be_run_is_deleted_as_it_resumes() {
        // Left by a version that did not check.
        let mut downloader = downloader()
            .with_partial_file(&gguf_file(), 3_000)
            .serving_header(&gguf_file(), exotic_header());
        let mut queue = requested(&downloader);

        let (finished, reported) = run_next(&mut queue, &mut downloader);

        assert_eq!(reported, []);
        assert_eq!(
            finished.error(),
            Some(&ApplicationError::Unusable(Reason::UnknownTensorType(
                "145".to_owned()
            )))
        );
        assert_eq!(on_disk(&downloader, &remote_file()), [0]);
    }

    #[test]
    fn a_download_stopped_at_its_header_is_neither_resumed_nor_kept_only_removed() {
        let mut downloader = downloader().serving_header(&gguf_file(), exotic_header());
        let mut list = FakeDownloadList::default();
        let mut queue = requested(&downloader);
        keep_downloads(&mut queue, &mut list).unwrap();
        assert_eq!(list.load().unwrap().len(), 1);

        download_next(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
        );
        keep_downloads(&mut queue, &mut list).unwrap();
        queue.resume(&key());
        request_download(&mut queue, &downloader, remote_file(), licence());

        assert_eq!(only_state(&queue), unknown_type());
        assert!(queue.start_next().is_none());
        assert_eq!(list.load().unwrap(), []);
        cancel_download(&mut queue, &mut downloader, &key()).unwrap();
        assert_eq!(queue.downloads().count(), 0);
    }

    #[test]
    fn a_download_cancelled_as_its_header_is_refused_is_cancelled() {
        let mut downloader = downloader().serving_header(&gguf_file(), exotic_header());
        let mut queue = requested(&downloader);
        let job = queue.start_next().unwrap();
        let finished = run(&mut downloader, job, &mut |_| {});
        cancel_download(&mut queue, &mut downloader, &key()).unwrap();

        let added = finish_download(
            &mut queue,
            &mut downloader,
            &mut FakeModelLibrary::default(),
            &clock(),
            finished,
        );

        assert_eq!(added, Ok(None));
        assert_eq!(queue.downloads().count(), 0);
    }

    #[test]
    fn a_refused_file_that_cannot_be_deleted_can_be_tried_again() {
        let failure = DownloadError::Storage("read-only".to_owned());
        let mut downloader = downloader()
            .serving_header(&gguf_file(), exotic_header())
            .refusing_to_discard_with(failure.clone());
        let mut queue = requested(&downloader);

        let (finished, _) = run_next(&mut queue, &mut downloader);

        assert_eq!(finished.error(), Some(&ApplicationError::Download(failure)));
    }

    #[test]
    fn a_model_larger_than_the_machine_s_memory_is_stopped_at_its_header() {
        // 4,000 bytes of weights fit in 10,000, not with a conversation.
        let hungry = HeaderFacts {
            conversation: ConversationMemory {
                bytes_per_token: Some(100),
                trained_context: None,
            },
            ..gguf_chat_header()
        };
        let mut downloader = downloader().serving_header(&gguf_file(), FileHeader::Read(hungry));
        let mut queue = requested(&downloader);

        let (finished, _) = run_next(&mut queue, &mut downloader);

        assert!(matches!(
            finished.error(),
            Some(ApplicationError::Unusable(Reason::TooLarge(Some(_))))
        ));
    }
}
