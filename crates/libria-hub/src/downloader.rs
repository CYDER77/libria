use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::ControlFlow;
use std::path::{Component, Path, PathBuf};
use std::pin::pin;
use std::time::{Duration, UNIX_EPOCH};

use futures::StreamExt;
use hf_hub::HFClient;
use hf_hub::repository::download::HFByteStream;
use libria_application::ports::{
    DownloadError, DownloadListener, DownloadOutcome, DownloadedFile, ModelDownloader,
};
use libria_domain::{AccessRefusal, Checksum, DownloadProgress, RemoteFile, Timestamp};

use crate::client::HubClient;
use crate::failure::{Asked, Failure};
use crate::hasher::FileHasher;
use crate::header::HeaderWatch;
use crate::saved_hash;

/// How often a download waiting for the hub (its answer, or the next piece
/// of the file) asks `listener` again whether to go on: a pause or a
/// cancel takes effect within this time, even when no byte comes.
const ASK_EVERY: Duration = Duration::from_millis(250);

/// How much of a file is read back at most between two questions to
/// `listener`.
const READ_PIECE: usize = 1024 * 1024;

/// How many bytes a download writes between two saves of their checksum:
/// an app killed in the middle of a download reads back at most this much
/// when the download resumes.
const SAVE_EVERY: u64 = 128 * 1024 * 1024;

/// The hub's answer to a download: how many bytes it says will come, and
/// the bytes.
type Answer = (Option<u64>, HFByteStream);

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

    /// Waits for `future` on the client's runtime and gives its output.
    /// Meanwhile asks `listener` again, with `written` of `total`
    /// bytes, every [`ASK_EVERY`]; gives `None`, dropping `future`, once it
    /// says to stop.
    fn wait_for<F: Future>(
        &self,
        future: F,
        (written, total): (u64, u64),
        listener: &mut dyn DownloadListener,
    ) -> Result<Option<F::Output>, DownloadError> {
        let mut future = pin!(future);
        loop {
            // The timer is made inside the runtime, which tokio requires.
            let waited = self
                .client
                .block_on(async { tokio::time::timeout(ASK_EVERY, future.as_mut()).await });
            match waited {
                Ok(output) => return Ok(Some(output)),
                Err(_) if report(listener, written, total)?.is_break() => return Ok(None),
                Err(_) => {}
            }
        }
    }

    /// Asks the hub for the bytes of `file` from `start` to its end, without
    /// a token, then with the user's when the hub wants one; gives `None`
    /// when `listener` says to stop before the hub answers.
    fn request(
        &self,
        file: &RemoteFile,
        start: u64,
        listener: &mut dyn DownloadListener,
    ) -> Result<Option<Answer>, DownloadError> {
        let anonymous = self.client.hub();
        let answer = self.request_as(anonymous, Asked::Anonymously, file, start, listener);
        if answer.as_ref().err() != Some(&DownloadError::AccessRefused(AccessRefusal::NoToken)) {
            return answer;
        }
        let Some(token) = self.client.token() else {
            return answer;
        };
        let hub = self
            .client
            .hub_with(&token)
            .map_err(|error| Failure::from_hf(&error, Asked::WithToken))?;
        self.request_as(&hub, Asked::WithToken, file, start, listener)
    }

    /// The same, through `hub`, which asks as `asked` says.
    fn request_as(
        &self,
        hub: &HFClient,
        asked: Asked,
        file: &RemoteFile,
        start: u64,
        listener: &mut dyn DownloadListener,
    ) -> Result<Option<Answer>, DownloadError> {
        let total = file.file.size_bytes();
        let repository = hub.model(file.repository.owner(), file.repository.name());
        let sending = repository
            .download_file_stream()
            .filename(file.file.name())
            .range(start..total)
            .send();
        match self.wait_for(sending, (start, total), listener)? {
            Some(answer) => answer
                .map(Some)
                .map_err(|error| Failure::from_hf(&error, asked).into()),
            None => Ok(None),
        }
    }

    /// Downloads the bytes `partial` lacks, writing them as they come and
    /// reporting the progress after each piece, and while none comes, and
    /// the file's header once it has arrived, until the file is complete or
    /// `listener` says to stop.
    fn fetch(
        &self,
        file: &RemoteFile,
        partial: &mut PartialFile,
        header: &mut HeaderWatch,
        listener: &mut dyn DownloadListener,
    ) -> Result<ControlFlow<()>, DownloadError> {
        let total = file.file.size_bytes();
        let start = partial.written;
        let Some((length, mut stream)) = self.request(file, start, listener)? else {
            return Ok(ControlFlow::Break(()));
        };
        if start > 0 && length == Some(total) {
            tracing::warn!(
                file = file.file.name(),
                "the hub sent the whole file, not the rest: starting again"
            );
            partial.restart().map_err(storage)?;
        }
        loop {
            let next = self.wait_for(stream.next(), (partial.written, total), listener)?;
            let Some(next) = next else {
                return Ok(ControlFlow::Break(()));
            };
            let Some(piece) = next else {
                break;
            };
            let bytes = piece.map_err(|error| {
                DownloadError::from(Failure::from_hf(&error, Asked::Anonymously))
            })?;
            if bytes.len() as u64 > total - partial.written {
                return Err(DownloadError::Network(format!(
                    "the hub sent more than the {total} bytes of {}",
                    file.file.name()
                )));
            }
            partial.write(&bytes).map_err(storage)?;
            if tell_header(listener, header, &partial.path, partial.written).is_break()
                || report(listener, partial.written, total)?.is_break()
            {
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

    fn bytes_on_disk(&self, file: &RemoteFile) -> Result<u64, DownloadError> {
        let final_path = self.final_path(file)?;
        let total = file.file.size_bytes();
        if is_left_complete(&final_path, total).map_err(storage)? {
            return Ok(total);
        }
        size_of(&partial_path(&final_path)).map_err(storage)
    }

    fn download(
        &mut self,
        file: &RemoteFile,
        listener: &mut dyn DownloadListener,
    ) -> Result<DownloadOutcome, DownloadError> {
        let final_path = self.final_path(file)?;
        let total = file.file.size_bytes();
        let expected = file.file.checksum();
        let mut header = HeaderWatch::of(file.file.name(), total);
        if is_left_complete(&final_path, total).map_err(storage)? {
            if tell_header(listener, &mut header, &final_path, total).is_break() {
                return Ok(DownloadOutcome::Cancelled);
            }
            return check_left_complete(final_path, expected, total, listener);
        }
        let partial_path = partial_path(&final_path);
        // Before anything is asked of the hub, or gigabytes are read back.
        // More bytes than the file has are not its start: they go below.
        let kept = size_of(&partial_path)
            .map(|kept| if kept > total { 0 } else { kept })
            .map_err(storage)?;
        if tell_header(listener, &mut header, &partial_path, kept).is_break() {
            return Ok(DownloadOutcome::Cancelled);
        }
        let Some(mut partial) = PartialFile::read_back(partial_path, expected, total, listener)?
        else {
            return Ok(DownloadOutcome::Cancelled);
        };
        let flow = if partial.written < total {
            let fetched = self.fetch(file, &mut partial, &mut header, listener);
            if !matches!(fetched, Ok(ControlFlow::Continue(()))) {
                // What arrived is kept for the next download, and so is
                // its checksum.
                partial.keep_state();
            }
            fetched?
        } else {
            // An earlier download got every byte but stopped before the
            // file was renamed.
            report(listener, total, total)?
        };
        if flow.is_break() {
            return Ok(DownloadOutcome::Cancelled);
        }
        let took_up_a_saved_state = partial.took_up_a_saved_state;
        let checksum = partial.finish(&final_path).map_err(storage)?;
        if took_up_a_saved_state && checksum != *expected {
            // A saved state that does not match the bytes kept (a file
            // changed behind the app's back) must not cost the download:
            // the whole file decides.
            tracing::warn!(
                file = file.file.name(),
                "the checksum saved for the partial download did not match: reading the file back"
            );
            return check_left_complete(final_path, expected, total, listener);
        }
        Ok(DownloadOutcome::Complete(DownloadedFile {
            path: final_path,
            checksum,
        }))
    }

    fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError> {
        let final_path = self.final_path(file)?;
        let partial = partial_path(&final_path);
        remove_if_present(&partial).map_err(storage)?;
        saved_hash::remove(&partial).map_err(storage)?;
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
/// before `cutoff`, with their saved checksums, and adds their paths to
/// `discarded`. A saved checksum last written before `cutoff` goes too,
/// whatever became of its file: losing one only costs reading the bytes
/// back. A folder that does not exist yet holds none. Links are not
/// followed, so nothing outside the models folder is ever deleted.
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
        } else if kind.is_file() && written_at(&entry.metadata()?)? < cutoff {
            if path.extension() == Some(OsStr::new("part")) {
                fs::remove_file(&path)?;
                saved_hash::remove(&path)?;
                discarded.push(path);
            } else if saved_hash::is_state_path(&path) {
                remove_if_present(&path)?;
            }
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

/// A file being downloaded: its bytes on disk so far, and the checksum of
/// those bytes, of the kind the hub publishes for the file, computed as
/// they are written. The file is only created when its first bytes
/// arrive, so a download refused by the hub leaves nothing behind. A
/// SHA-256 computation is saved beside it now and then, and when the
/// download stops, for the next one to take up.
struct PartialFile {
    path: PathBuf,
    file: Option<File>,
    hasher: FileHasher,
    /// The checksum the hub published, whose kind the computation is of.
    expected: Checksum,
    /// The file's size, which a Git blob id covers.
    total: u64,
    written: u64,
    /// How many bytes the state saved on disk covers.
    saved: u64,
    /// Whether the computation was taken up from a saved state rather than
    /// from the bytes themselves.
    took_up_a_saved_state: bool,
}

impl PartialFile {
    /// The partial file at `path`, if an earlier download left one, read
    /// back for a checksum of the kind of `expected`; `None` when
    /// `listener`, asked meanwhile with the bytes kept of the file's
    /// `total`, says to stop. More bytes than the file has cannot be its
    /// start: they are deleted.
    fn read_back(
        path: PathBuf,
        expected: &Checksum,
        total: u64,
        listener: &mut dyn DownloadListener,
    ) -> Result<Option<Self>, DownloadError> {
        let mut partial = Self {
            path,
            file: None,
            hasher: FileHasher::like(expected, total),
            expected: expected.clone(),
            total,
            written: 0,
            saved: 0,
            took_up_a_saved_state: false,
        };
        let kept = size_of(&partial.path).map_err(storage)?;
        if kept > total {
            tracing::warn!(path = %partial.path.display(), "partial file longer than the file: starting again");
            partial.restart().map_err(storage)?;
        } else if kept == 0 {
            // A state left without its bytes belongs to no download now.
            saved_hash::remove(&partial.path).map_err(storage)?;
        } else {
            partial.take_up_saved_state(kept);
            if partial.saved < kept {
                let read = hash_file(
                    &partial.path,
                    &mut partial.hasher,
                    partial.saved,
                    (kept, total),
                    listener,
                )?;
                let Some(read) = read else {
                    return Ok(None);
                };
                partial.written = read;
            } else {
                partial.written = kept;
            }
        }
        Ok(Some(partial))
    }

    /// Takes up the SHA-256 computation saved for the first bytes of the
    /// file, if one was saved for at most the `kept` bytes there: the
    /// bytes after it are then all that is read back.
    fn take_up_saved_state(&mut self, kept: u64) {
        if !matches!(self.hasher, FileHasher::Sha256(_)) {
            return;
        }
        if let Some(saved) = saved_hash::load(&self.path).filter(|saved| saved.covered <= kept) {
            self.hasher = FileHasher::Sha256(saved.hasher);
            self.saved = saved.covered;
            self.took_up_a_saved_state = true;
        }
    }

    /// Saves the SHA-256 computation of the bytes written so far, once
    /// they are on the disk, so that a state never covers bytes the disk
    /// may not have. A Git blob id is not saved: its file is small, and
    /// read back.
    fn save_state(&mut self) -> io::Result<()> {
        let FileHasher::Sha256(hasher) = &self.hasher else {
            return Ok(());
        };
        if let Some(file) = &self.file {
            file.sync_data()?;
        }
        saved_hash::save(&self.path, self.written, hasher)?;
        self.saved = self.written;
        Ok(())
    }

    /// Saves the computation for the next download, when it covers more
    /// than the state saved. Without it the next download reads the bytes
    /// back, so a failure is only logged.
    fn keep_state(&mut self) {
        if self.written > self.saved
            && let Err(error) = self.save_state()
        {
            tracing::warn!(path = %self.path.display(), "could not save the checksum of a partial download: {error}");
        }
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
        if self.written - self.saved >= SAVE_EVERY {
            self.keep_state();
        }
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
        saved_hash::remove(&self.path)?;
        self.hasher = FileHasher::like(&self.expected, self.total);
        self.written = 0;
        self.saved = 0;
        self.took_up_a_saved_state = false;
        Ok(())
    }

    /// Makes sure every byte is on the disk, gives the file its own name,
    /// `final_path`, and gives the checksum of its content.
    fn finish(self, final_path: &Path) -> io::Result<Checksum> {
        if let Some(file) = self.file {
            file.sync_data()?;
        }
        fs::rename(&self.path, final_path)?;
        // A state left behind is deleted with the abandoned downloads.
        if let Err(error) = saved_hash::remove(&self.path) {
            tracing::warn!(path = %self.path.display(), "could not delete the checksum saved for a download: {error}");
        }
        self.hasher.finish()
    }
}

/// Whether an earlier download left the file at `final_path` complete,
/// with all its `total` bytes. That download may have ended just before
/// the app closed, its model never entering the library.
fn is_left_complete(final_path: &Path, total: u64) -> io::Result<bool> {
    Ok(size_of(final_path)? == total && final_path.is_file())
}

/// Reads back the complete file at `final_path` for a checksum of the
/// kind of `expected`, which costs no download; the caller compares the
/// two. Reports all its `total` bytes once read, and asks `listener`
/// again meanwhile, stopping when it says so.
fn check_left_complete(
    final_path: PathBuf,
    expected: &Checksum,
    total: u64,
    listener: &mut dyn DownloadListener,
) -> Result<DownloadOutcome, DownloadError> {
    let mut hasher = FileHasher::like(expected, total);
    let read = hash_file(&final_path, &mut hasher, 0, (total, total), listener)?;
    if read.is_none() || report(listener, total, total)?.is_break() {
        return Ok(DownloadOutcome::Cancelled);
    }
    Ok(DownloadOutcome::Complete(DownloadedFile {
        path: final_path,
        checksum: hasher.finish().map_err(storage)?,
    }))
}

/// Feeds `hasher` the bytes of the file at `path` from its byte `from` on,
/// and gives how many bytes the file has. A file of gigabytes takes a
/// while to read: after each piece read, while bytes remain, asks
/// `listener` again, with `shown` (bytes written and total), and gives
/// `None` once it says to stop.
fn hash_file(
    path: &Path,
    hasher: &mut FileHasher,
    from: u64,
    shown: (u64, u64),
    listener: &mut dyn DownloadListener,
) -> Result<Option<u64>, DownloadError> {
    let mut file = File::open(path).map_err(storage)?;
    let size = file.metadata().map_err(storage)?.len();
    file.seek(SeekFrom::Start(from)).map_err(storage)?;
    let mut buffer = vec![0; READ_PIECE];
    let mut position = from;
    loop {
        let read = file.read(&mut buffer).map_err(storage)?;
        if read == 0 {
            return Ok(Some(position));
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
        position += read as u64;
        if position < size && report(listener, shown.0, shown.1)?.is_break() {
            return Ok(None);
        }
    }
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

/// Tells `listener` the header of the file at `path`, the first time its
/// `written` bytes hold it, and gives its answer.
fn tell_header(
    listener: &mut dyn DownloadListener,
    header: &mut HeaderWatch,
    path: &Path,
    written: u64,
) -> ControlFlow<()> {
    match header.look(path, written) {
        Some(header) => listener.on_header(&header),
        None => ControlFlow::Continue(()),
    }
}

/// Hands `written` out of `total` bytes to `listener`, and gives its
/// answer.
fn report(
    listener: &mut dyn DownloadListener,
    written: u64,
    total: u64,
) -> Result<ControlFlow<()>, DownloadError> {
    let progress = DownloadProgress::new(written, total)
        .map_err(|error| DownloadError::Storage(error.to_string()))?;
    Ok(listener.on_progress(progress))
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
