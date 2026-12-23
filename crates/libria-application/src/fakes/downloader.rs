use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use libria_domain::{Checksum, DownloadProgress, FileHeader, RemoteFile, Timestamp};

use crate::ports::{
    DownloadError, DownloadListener, DownloadOutcome, DownloadedFile, ModelDownloader,
};

/// A downloader that pretends to fetch files, in steps of a set number of
/// bytes, and keeps count of the bytes each file has on disk, so use cases
/// can be tested without a network or a disk. It can be told how much
/// space is free, that a file is already partly there, that the content
/// served is damaged, what header a file has, that the connection drops, or
/// that files cannot be deleted. It tells the header of a file, when it was
/// given one, with the first bytes it has of it.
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
    served_checksums: Vec<(RemoteFile, Checksum)>,
    headers: Vec<(RemoteFile, FileHeader)>,
    connection_drop: Option<(u64, DownloadError)>,
    discard_failure: Option<DownloadError>,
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
                headers: Vec::new(),
                connection_drop: None,
                discard_failure: None,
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
    /// checksum rather than the catalogue's, as a damaged file would.
    pub fn serving_content_with(self, file: &RemoteFile, checksum: impl Into<Checksum>) -> Self {
        self.lock()
            .served_checksums
            .push((file.clone(), checksum.into()));
        self
    }

    /// The same downloader, where the first bytes of `file` are `header`.
    pub fn serving_header(self, file: &RemoteFile, header: FileHeader) -> Self {
        self.lock().headers.push((file.clone(), header));
        self
    }

    /// The same downloader, but the connection of the next download drops
    /// with `error` once its file has `at_byte` bytes on disk. Only once:
    /// the downloads after it go through.
    pub fn dropping_connection_at(self, at_byte: u64, error: DownloadError) -> Self {
        self.lock().connection_drop = Some((at_byte, error));
        self
    }

    /// The same downloader, but deleting a file fails with `error`, every
    /// time, as on a disk that became read-only.
    pub fn refusing_to_discard_with(self, error: DownloadError) -> Self {
        self.lock().discard_failure = Some(error);
        self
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

    fn set_on_disk(&mut self, file: &RemoteFile, bytes: u64, written_at: Timestamp) {
        self.on_disk.retain(|on_disk| on_disk.file != *file);
        self.on_disk.push(OnDisk {
            file: file.clone(),
            bytes,
            written_at,
        });
    }

    /// The header it serves for `file`, if it was given one.
    fn header_of(&self, file: &RemoteFile) -> Option<FileHeader> {
        self.headers
            .iter()
            .find(|(served, _)| served == file)
            .map(|(_, header)| header.clone())
    }

    /// The checksum of the content it serves for `file`: the catalogue's,
    /// unless told otherwise.
    fn served_checksum(&self, file: &RemoteFile) -> Checksum {
        self.served_checksums
            .iter()
            .find(|(served, _)| served == file)
            .map_or_else(
                || file.file.checksum().clone(),
                |(_, checksum)| checksum.clone(),
            )
    }
}

impl ModelDownloader for FakeModelDownloader {
    fn available_space(&self) -> Result<u64, DownloadError> {
        Ok(self.lock().available_space)
    }

    fn bytes_on_disk(&self, file: &RemoteFile) -> Result<u64, DownloadError> {
        Ok(self.lock().bytes_on_disk(file))
    }

    fn download(
        &mut self,
        file: &RemoteFile,
        listener: &mut dyn DownloadListener,
    ) -> Result<DownloadOutcome, DownloadError> {
        let total = file.file.size_bytes();
        let (mut written, step_bytes, connection_drop, mut header) = {
            let mut state = self.lock();
            // A file left complete is checked again rather than fetched.
            let written = state.bytes_on_disk(file).min(total);
            state.download_calls.push(DownloadCall {
                file: file.clone(),
                from_byte: written,
            });
            (
                written,
                state.step_bytes,
                state.connection_drop.take(),
                state.header_of(file),
            )
        };
        let stop_at = connection_drop
            .as_ref()
            .map_or(total, |(at_byte, _)| (*at_byte).min(total));
        if written > 0
            && let Some(header) = header.take()
            && listener.on_header(&header).is_break()
        {
            return Ok(DownloadOutcome::Cancelled);
        }
        if written == total {
            let progress = DownloadProgress::new(total, total)
                .map_err(|error| DownloadError::Storage(error.to_string()))?;
            if listener.on_progress(progress).is_break() {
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
            if let Some(header) = header.take()
                && listener.on_header(&header).is_break()
            {
                return Ok(DownloadOutcome::Cancelled);
            }
            if listener.on_progress(progress).is_break() {
                return Ok(DownloadOutcome::Cancelled);
            }
        }
        if let Some((_, error)) = connection_drop.filter(|_| written < total) {
            return Err(error);
        }
        Ok(DownloadOutcome::Complete(DownloadedFile {
            path: Self::path_of(file),
            checksum: self.lock().served_checksum(file),
        }))
    }

    fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError> {
        let mut state = self.lock();
        if let Some(error) = &state.discard_failure {
            return Err(error.clone());
        }
        state.on_disk.retain(|on_disk| on_disk.file != *file);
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
    use std::ops::ControlFlow;

    use libria_domain::{ModelFile, RepositoryId, Sha256};

    use super::*;

    // The rules every downloader follows, the Hugging Face one included.
    mod contract {
        use libria_domain::FileHeader;

        use crate::contract::model_downloader::ServedFile;
        use crate::fakes::FakeModelDownloader;
        use crate::ports::DownloadError;

        /// A fake downloader serving `files`, 16 KiB at a time. It has no
        /// content to serve: the checksum it gives is the catalogue's, of
        /// whichever kind, which the contract makes the content's. Nor does
        /// it read it: a GGUF file of the contract holds no GGUF header.
        fn serving(files: Vec<ServedFile>) -> FakeModelDownloader {
            let downloader = files
                .iter()
                .filter(|served| served.file.file.name().ends_with(".gguf"))
                .fold(
                    FakeModelDownloader::default().in_steps_of(16 * 1024),
                    |downloader, served| {
                        downloader.serving_header(&served.file, FileHeader::Damaged)
                    },
                );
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
            .download(&remote_file(), &mut |progress: DownloadProgress| {
                reported.push(progress.downloaded_bytes());
                ControlFlow::Continue(())
            })
            .unwrap();
        reported
    }

    #[test]
    fn clones_share_one_disk_and_one_record_of_calls() {
        let mut downloader = FakeModelDownloader::default();
        let mut clone = downloader.clone();

        download(&mut downloader);
        clone.discard(&remote_file()).unwrap();

        assert_eq!(downloader.bytes_on_disk(&remote_file()), Ok(0));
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
