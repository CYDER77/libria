use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use libria_domain::{DownloadProgress, RemoteFile, Sha256, Timestamp};

use crate::ports::{DownloadError, DownloadOutcome, DownloadedFile, ModelDownloader};

/// A downloader that pretends to fetch files, in steps of a set number of
/// bytes, and keeps count of the bytes each file has on disk, so use cases
/// can be tested without a network or a disk. It can be told how much
/// space is free, that a file is already partly there, that the content
/// served is damaged, or that the connection drops.
///
/// Files are written in `/downloads/<repository>/<file name>`, with a
/// `.part` extension while partial. It has no clock: what it writes is
/// dated at the Unix epoch.
///
/// Clones share one disk and one record of calls, as two downloaders on
/// the same folder would: one can download on a thread while the other
/// measures or deletes partial files on another.
#[derive(Debug, Clone)]
pub struct FakeModelDownloader {
    // An `Arc<Mutex<…>>` is state shared by every clone, which one thread
    // at a time may change.
    state: Arc<Mutex<State>>,
}

#[derive(Debug)]
struct State {
    available_space: u64,
    step_bytes: u64,
    on_disk: Vec<OnDisk>,
    served_checksums: Vec<(RemoteFile, Sha256)>,
    connection_drop: Option<(u64, DownloadError)>,
    download_calls: Vec<DownloadCall>,
}

/// What the fake's disk holds of one file.
#[derive(Debug)]
struct OnDisk {
    file: RemoteFile,
    bytes: u64,
    written_at: Timestamp,
}

/// What the downloader was asked in one call to `download`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadCall {
    /// The file to download.
    pub file: RemoteFile,
    /// The byte it started from: the size of the partial file it found.
    pub from_byte: u64,
}

impl Default for FakeModelDownloader {
    /// A downloader with all the space it needs, that fetches 1 MiB at a
    /// time and finds nothing on disk.
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                available_space: u64::MAX,
                step_bytes: 1024 * 1024,
                on_disk: Vec::new(),
                served_checksums: Vec::new(),
                connection_drop: None,
                download_calls: Vec::new(),
            })),
        }
    }
}

impl FakeModelDownloader {
    /// The same downloader, with `bytes` free on its disk.
    pub fn with_available_space(self, bytes: u64) -> Self {
        self.lock().available_space = bytes;
        self
    }

    /// The same downloader, fetching `bytes` at a time and reporting the
    /// progress after each step. A step of 0 bytes counts as 1.
    pub fn in_steps_of(self, bytes: u64) -> Self {
        self.lock().step_bytes = bytes.max(1);
        self
    }

    /// The same downloader, where an earlier download left the first
    /// `bytes` of `file` on disk.
    pub fn with_partial_file(self, file: &RemoteFile, bytes: u64) -> Self {
        self.with_partial_file_written_at(file, bytes, Timestamp::from_unix_millis(0))
    }

    /// The same downloader, where an earlier download left the first
    /// `bytes` of `file` on disk, last written at `written_at`.
    pub fn with_partial_file_written_at(
        self,
        file: &RemoteFile,
        bytes: u64,
        written_at: Timestamp,
    ) -> Self {
        self.lock().set_on_disk(file, bytes, written_at);
        self
    }

    /// The same downloader, but the content it serves for `file` has this
    /// SHA-256 rather than the catalogue's, as a damaged file would.
    pub fn serving_content_with(self, file: &RemoteFile, sha256: Sha256) -> Self {
        self.lock().served_checksums.push((file.clone(), sha256));
        self
    }

    /// The same downloader, but the connection of the next download drops
    /// with `error` once its file has `at_byte` bytes on disk. Only once:
    /// the downloads after it go through.
    pub fn dropping_connection_at(self, at_byte: u64, error: DownloadError) -> Self {
        self.lock().connection_drop = Some((at_byte, error));
        self
    }

    /// How many bytes of `file` are on disk: 0 when none, its size once
    /// complete.
    pub fn bytes_on_disk(&self, file: &RemoteFile) -> u64 {
        self.lock().bytes_on_disk(file)
    }

    /// Every download it or its clones were asked for, oldest first.
    pub fn download_calls(&self) -> Vec<DownloadCall> {
        self.lock().download_calls.clone()
    }

    /// Where `file` is written.
    pub fn path_of(file: &RemoteFile) -> PathBuf {
        PathBuf::from("/downloads")
            .join(file.repository.as_str())
            .join(file.file.name())
    }

    /// Where `file` is kept while partial.
    fn partial_path_of(file: &RemoteFile) -> PathBuf {
        let mut path = Self::path_of(file).into_os_string();
        path.push(".part");
        PathBuf::from(path)
    }

    /// The shared state. A test that panicked while holding it leaves it
    /// as it was, which is still worth reading.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn bytes_on_disk(&self, file: &RemoteFile) -> u64 {
        self.on_disk
            .iter()
            .find(|on_disk| on_disk.file == *file)
            .map_or(0, |on_disk| on_disk.bytes)
    }

    /// The bytes of `file` an unfinished download left; 0 once complete.
    fn partial_size(&self, file: &RemoteFile) -> u64 {
        let bytes = self.bytes_on_disk(file);
        if bytes < file.file.size_bytes() {
            bytes
        } else {
            0
        }
    }

    fn set_on_disk(&mut self, file: &RemoteFile, bytes: u64, written_at: Timestamp) {
        self.on_disk.retain(|on_disk| on_disk.file != *file);
        self.on_disk.push(OnDisk {
            file: file.clone(),
            bytes,
            written_at,
        });
    }

    /// The SHA-256 of the content it serves for `file`.
    fn served_checksum(&self, file: &RemoteFile) -> Sha256 {
        self.served_checksums
            .iter()
            .find(|(served, _)| served == file)
            .map_or_else(|| file.file.sha256().clone(), |(_, sha256)| sha256.clone())
    }
}

impl ModelDownloader for FakeModelDownloader {
    fn available_space(&self) -> Result<u64, DownloadError> {
        Ok(self.lock().available_space)
    }

    fn partial_size(&self, file: &RemoteFile) -> Result<u64, DownloadError> {
        Ok(self.lock().partial_size(file))
    }

    fn download(
        &mut self,
        file: &RemoteFile,
        on_progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<DownloadOutcome, DownloadError> {
        let total = file.file.size_bytes();
        let (mut written, step_bytes, connection_drop) = {
            let mut state = self.lock();
            // A file left complete is checked again rather than fetched.
            let written = state.bytes_on_disk(file).min(total);
            state.download_calls.push(DownloadCall {
                file: file.clone(),
                from_byte: written,
            });
            (written, state.step_bytes, state.connection_drop.take())
        };
        let stop_at = connection_drop
            .as_ref()
            .map_or(total, |(at_byte, _)| (*at_byte).min(total));
        if written == total {
            let progress = DownloadProgress::new(total, total)
                .map_err(|error| DownloadError::Storage(error.to_string()))?;
            if on_progress(progress).is_break() {
                return Ok(DownloadOutcome::Cancelled);
            }
        }
        while written < stop_at {
            written += step_bytes.min(stop_at - written);
            self.lock()
                .set_on_disk(file, written, Timestamp::from_unix_millis(0));
            let progress = DownloadProgress::new(written, total)
                .map_err(|error| DownloadError::Storage(error.to_string()))?;
            // Called without the lock, so that it may use a clone.
            if on_progress(progress).is_break() {
                return Ok(DownloadOutcome::Cancelled);
            }
        }
        if let Some((_, error)) = connection_drop.filter(|_| written < total) {
            return Err(error);
        }
        Ok(DownloadOutcome::Complete(DownloadedFile {
            path: Self::path_of(file),
            sha256: self.lock().served_checksum(file),
        }))
    }

    fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError> {
        self.lock().on_disk.retain(|on_disk| on_disk.file != *file);
        Ok(())
    }

    fn discard_partials_written_before(
        &mut self,
        cutoff: Timestamp,
    ) -> Result<Vec<PathBuf>, DownloadError> {
        let abandoned = |on_disk: &OnDisk| {
            on_disk.bytes < on_disk.file.file.size_bytes() && on_disk.written_at < cutoff
        };
        let mut state = self.lock();
        let discarded = state
            .on_disk
            .iter()
            .filter(|on_disk| abandoned(on_disk))
            .map(|on_disk| Self::partial_path_of(&on_disk.file))
            .collect();
        state.on_disk.retain(|on_disk| !abandoned(on_disk));
        Ok(discarded)
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelFile, RepositoryId};

    use super::*;

    // The rules every downloader follows, the Hugging Face one included.
    mod contract {
        use crate::contract::model_downloader::ServedFile;
        use crate::fakes::FakeModelDownloader;
        use crate::ports::DownloadError;

        /// A fake downloader serving `files`, 16 KiB at a time. It has no
        /// content to serve: the checksum it gives is the catalogue's, which
        /// the contract makes the content's.
        fn serving(files: Vec<ServedFile>) -> FakeModelDownloader {
            let downloader = FakeModelDownloader::default().in_steps_of(16 * 1024);
            let drop = files.iter().find_map(|served| served.connection_drops_at);
            match drop {
                Some(at_byte) => downloader.dropping_connection_at(
                    at_byte,
                    DownloadError::Network("connection reset".to_owned()),
                ),
                None => downloader,
            }
        }

        crate::model_downloader_contract!(serving);
    }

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

    fn download(downloader: &mut FakeModelDownloader) -> Vec<u64> {
        let mut reported = Vec::new();
        downloader
            .download(&remote_file(), &mut |progress| {
                reported.push(progress.downloaded_bytes());
                ControlFlow::Continue(())
            })
            .unwrap();
        reported
    }

    #[test]
    fn a_complete_file_is_not_a_partial_one() {
        let mut downloader = FakeModelDownloader::default();

        download(&mut downloader);

        assert_eq!(downloader.bytes_on_disk(&remote_file()), 4_000);
        assert_eq!(downloader.partial_size(&remote_file()), Ok(0));
    }

    #[test]
    fn clones_share_one_disk_and_one_record_of_calls() {
        let mut downloader = FakeModelDownloader::default();
        let mut clone = downloader.clone();

        download(&mut downloader);
        clone.discard(&remote_file()).unwrap();

        assert_eq!(downloader.bytes_on_disk(&remote_file()), 0);
        assert_eq!(clone.download_calls().len(), 1);
    }

    #[test]
    fn a_step_of_zero_bytes_counts_as_one() {
        let mut downloader = FakeModelDownloader::default()
            .with_partial_file(&remote_file(), 3_998)
            .in_steps_of(0);

        assert_eq!(download(&mut downloader), [3_999, 4_000]);
    }
}
