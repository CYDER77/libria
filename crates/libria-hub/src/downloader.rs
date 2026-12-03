use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::ops::ControlFlow;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use futures::StreamExt;
use hf_hub::repository::download::HFByteStream;
use libria_application::ports::{DownloadError, DownloadOutcome, DownloadedFile, ModelDownloader};
use libria_domain::{DownloadProgress, RemoteFile, Sha256, Timestamp};
use sha2::Digest;

use crate::client::HubClient;
use crate::failure::Failure;

/// Downloads model files from the Hugging Face hub into LibrIA's models
/// folder, never into the Hugging Face cache other tools share.
///
/// A file goes to `<models>/<owner>/<name>/<its path in the repository>`.
/// While incomplete it is kept beside, with a `.part` extension, and
/// renamed once every byte is there: a file under its own name is always
/// whole.
pub struct HubDownloader {
    client: HubClient,
    models_dir: PathBuf,
}

impl HubDownloader {
    /// A downloader that fetches files through `client` and writes them
    /// under `models_dir`. The caller chooses the folder; it is created on
    /// the first download.
    pub fn new(client: HubClient, models_dir: impl Into<PathBuf>) -> Self {
        Self {
            client,
            models_dir: models_dir.into(),
        }
    }

    /// Where `file` is written once complete, or a storage error when its
    /// repository or name would lead out of the models folder (`..`, an
    /// absolute path): they come from the network, so they are not
    /// trusted.
    fn final_path(&self, file: &RemoteFile) -> Result<PathBuf, DownloadError> {
        let mut path = self.models_dir.clone();
        append_inside(&mut path, file.repository.as_str())?;
        append_inside(&mut path, file.file.name())?;
        Ok(path)
    }

    /// Asks the hub for the bytes of `file` from `start` to its end.
    fn request(
        &self,
        file: &RemoteFile,
        start: u64,
    ) -> Result<(Option<u64>, HFByteStream), DownloadError> {
        let repository = self
            .client
            .hub()
            .model(file.repository.owner(), file.repository.name());
        self.client
            .block_on(
                repository
                    .download_file_stream()
                    .filename(file.file.name())
                    .range(start..file.file.size_bytes())
                    .send(),
            )
            .map_err(|error| Failure::from_hf(&error).into())
    }

    /// Downloads the bytes `partial` lacks, writing them as they come and
    /// reporting the progress after each piece, until the file is
    /// complete or `on_progress` says to stop.
    fn fetch(
        &self,
        file: &RemoteFile,
        partial: &mut PartialFile,
        on_progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, DownloadError> {
        let total = file.file.size_bytes();
        let start = partial.written;
        let (length, mut stream) = self.request(file, start)?;
        if start > 0 && length == Some(total) {
            tracing::warn!(
                file = file.file.name(),
                "the hub sent the whole file, not the rest: starting again"
            );
            partial.restart().map_err(storage)?;
        }
        while let Some(piece) = self.client.block_on(stream.next()) {
            let bytes = piece.map_err(|error| DownloadError::from(Failure::from_hf(&error)))?;
            if bytes.len() as u64 > total - partial.written {
                return Err(DownloadError::Network(format!(
                    "the hub sent more than the {total} bytes of {}",
                    file.file.name()
                )));
            }
            partial.write(&bytes).map_err(storage)?;
            if report(on_progress, partial.written, total)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        if partial.written < total {
            return Err(DownloadError::Network(format!(
                "the hub stopped after {} of the {total} bytes of {}",
                partial.written,
                file.file.name()
            )));
        }
        Ok(ControlFlow::Continue(()))
    }
}

impl ModelDownloader for HubDownloader {
    fn available_space(&self) -> Result<u64, DownloadError> {
        // The models folder may not exist yet; the disk it will be on is
        // the one of its closest existing parent.
        let existing = self
            .models_dir
            .ancestors()
            .find(|folder| folder.is_dir())
            .ok_or_else(|| {
                DownloadError::Storage(format!("no folder of {} exists", self.models_dir.display()))
            })?;
        fs4::available_space(existing).map_err(storage)
    }

    fn partial_size(&self, file: &RemoteFile) -> Result<u64, DownloadError> {
        size_of(&partial_path(&self.final_path(file)?)).map_err(storage)
    }

    fn download(
        &mut self,
        file: &RemoteFile,
        on_progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<DownloadOutcome, DownloadError> {
        let final_path = self.final_path(file)?;
        let total = file.file.size_bytes();
        if let Some(sha256) = check_left_complete(&final_path, total).map_err(storage)? {
            if report(on_progress, total, total)?.is_break() {
                return Ok(DownloadOutcome::Cancelled);
            }
            return Ok(DownloadOutcome::Complete(DownloadedFile {
                path: final_path,
                sha256,
            }));
        }
        let mut partial =
            PartialFile::read_back(partial_path(&final_path), total).map_err(storage)?;
        let flow = if partial.written < total {
            self.fetch(file, &mut partial, on_progress)?
        } else {
            // An earlier download got every byte but stopped before the
            // file was renamed.
            report(on_progress, total, total)?
        };
        if flow.is_break() {
            return Ok(DownloadOutcome::Cancelled);
        }
        let sha256 = partial.finish(&final_path).map_err(storage)?;
        Ok(DownloadOutcome::Complete(DownloadedFile {
            path: final_path,
            sha256,
        }))
    }

    fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError> {
        let final_path = self.final_path(file)?;
        remove_if_present(&partial_path(&final_path)).map_err(storage)?;
        remove_if_present(&final_path).map_err(storage)
    }

    fn discard_partials_written_before(
        &mut self,
        cutoff: Timestamp,
    ) -> Result<Vec<PathBuf>, DownloadError> {
        let mut discarded = Vec::new();
        discard_old_partials_in(&self.models_dir, cutoff, &mut discarded).map_err(storage)?;
        Ok(discarded)
    }
}

/// Deletes the partial files under `folder`, at any depth, last written
/// before `cutoff`, and adds their paths to `discarded`. A folder that
/// does not exist yet holds none. Links are not followed, so nothing
/// outside the models folder is ever deleted.
fn discard_old_partials_in(
    folder: &Path,
    cutoff: Timestamp,
    discarded: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        // The entry's own type: a link is neither a folder nor a file here.
        let kind = entry.file_type()?;
        if kind.is_dir() {
            discard_old_partials_in(&path, cutoff, discarded)?;
        } else if kind.is_file()
            && path.extension() == Some(OsStr::new("part"))
            && written_at(&entry.metadata()?)? < cutoff
        {
            fs::remove_file(&path)?;
            discarded.push(path);
        }
    }
    Ok(())
}

/// When a file was last written, as its file system recorded it.
fn written_at(metadata: &Metadata) -> io::Result<Timestamp> {
    let modified = metadata.modified()?;
    let millis = match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => {
            i64::try_from(before.duration().as_millis()).map_or(i64::MIN, |millis| -millis)
        }
    };
    Ok(Timestamp::from_unix_millis(millis))
}

/// A file being downloaded: its bytes on disk so far, and the SHA-256 of
/// those bytes, computed as they are written. The file is only created
/// when its first bytes arrive, so a download refused by the hub leaves
/// nothing behind.
struct PartialFile {
    path: PathBuf,
    file: Option<File>,
    hasher: sha2::Sha256,
    written: u64,
}

impl PartialFile {
    /// The partial file at `path`, if an earlier download left one, read
    /// back for the checksum. More bytes than the `total` the file has
    /// cannot be its start: they are deleted.
    fn read_back(path: PathBuf, total: u64) -> io::Result<Self> {
        let mut partial = Self {
            path,
            file: None,
            hasher: sha2::Sha256::new(),
            written: 0,
        };
        let kept = size_of(&partial.path)?;
        if kept > total {
            tracing::warn!(path = %partial.path.display(), "partial file longer than the file: starting again");
            remove_if_present(&partial.path)?;
        } else if kept > 0 {
            partial.hash_kept_bytes()?;
        }
        Ok(partial)
    }

    fn hash_kept_bytes(&mut self) -> io::Result<()> {
        self.written = hash_file(&self.path, &mut self.hasher)?;
        Ok(())
    }

    /// Adds `bytes` at the end of the file, creating it, and its folders,
    /// on the first call.
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let file = match &mut self.file {
            Some(file) => file,
            None => self.file.insert(Self::open_for_append(&self.path)?),
        };
        file.write_all(bytes)?;
        self.hasher.update(bytes);
        self.written += bytes.len() as u64;
        Ok(())
    }

    fn open_for_append(path: &Path) -> io::Result<File> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        OpenOptions::new().create(true).append(true).open(path)
    }

    /// Forgets the bytes kept, to download the file from its start.
    fn restart(&mut self) -> io::Result<()> {
        self.file = None;
        remove_if_present(&self.path)?;
        self.hasher = sha2::Sha256::new();
        self.written = 0;
        Ok(())
    }

    /// Makes sure every byte is on the disk, gives the file its own name,
    /// `final_path`, and gives the SHA-256 of its content.
    fn finish(self, final_path: &Path) -> io::Result<Sha256> {
        if let Some(file) = self.file {
            file.sync_data()?;
        }
        fs::rename(&self.path, final_path)?;
        sha256_of(self.hasher)
    }
}

/// The SHA-256 of the file at `final_path` when an earlier download left
/// it complete, with all its `total` bytes; `None` when there is no such
/// file there. That download may have ended just before the app closed,
/// its model never entering the library: reading the file back costs no
/// download. The caller compares the checksum with the catalogue's.
fn check_left_complete(final_path: &Path, total: u64) -> io::Result<Option<Sha256>> {
    if size_of(final_path)? != total || !final_path.is_file() {
        return Ok(None);
    }
    let mut hasher = sha2::Sha256::new();
    hash_file(final_path, &mut hasher)?;
    sha256_of(hasher).map(Some)
}

/// Feeds every byte of the file at `path` to `hasher`, and gives how many
/// there were.
fn hash_file(path: &Path, hasher: &mut sha2::Sha256) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 1024 * 1024];
    let mut hashed = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hashed);
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
        hashed += read as u64;
    }
}

/// The checksum `hasher` has computed.
fn sha256_of(hasher: sha2::Sha256) -> io::Result<Sha256> {
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Sha256::from_hex(&hex).map_err(io::Error::other)
}

/// Where `final_path` is kept while incomplete: beside it, with `.part`
/// added to its name.
fn partial_path(final_path: &Path) -> PathBuf {
    let mut name = final_path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    final_path.with_file_name(name)
}

/// Appends `relative`, a path written with `/`, to `base`, or refuses it
/// when it is empty or any of its parts is not a plain name.
fn append_inside(base: &mut PathBuf, relative: &str) -> Result<(), DownloadError> {
    let path = Path::new(relative);
    let plain = path
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if !plain || path.components().next().is_none() {
        return Err(DownloadError::Storage(format!(
            "{relative:?} would lead out of the models folder"
        )));
    }
    base.push(path);
    Ok(())
}

/// Hands `written` out of `total` bytes to `on_progress`, and gives its
/// answer.
fn report(
    on_progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    written: u64,
    total: u64,
) -> Result<ControlFlow<()>, DownloadError> {
    let progress = DownloadProgress::new(written, total)
        .map_err(|error| DownloadError::Storage(error.to_string()))?;
    Ok(on_progress(progress))
}

/// The size of the file at `path`; 0 when there is none.
fn size_of(path: &Path) -> io::Result<u64> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
}

/// Deletes the file at `path`; nothing there is not an error.
fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn storage(error: impl std::fmt::Display) -> DownloadError {
    DownloadError::Storage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_file_is_named_after_the_file_with_a_part_extension() {
        assert_eq!(
            partial_path(Path::new("/models/a/b/model.gguf")),
            Path::new("/models/a/b/model.gguf.part")
        );
    }

    #[test]
    fn a_path_of_plain_names_is_appended_part_by_part() {
        let mut path = PathBuf::from("/models");

        append_inside(&mut path, "Q5_K_M/model.gguf").unwrap();

        assert_eq!(path, Path::new("/models/Q5_K_M/model.gguf"));
    }

    #[test]
    fn a_path_leading_out_or_naming_nothing_is_refused() {
        for relative in ["../x.gguf", "a/../../x.gguf", "/etc/x.gguf", "", "."] {
            let mut path = PathBuf::from("/models");

            let result = append_inside(&mut path, relative);

            assert!(
                matches!(result, Err(DownloadError::Storage(_))),
                "{relative:?}"
            );
        }
    }
}
