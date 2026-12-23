//! The downloads the user asked for, kept from one run of the app to the
//! next: [`keep_downloads`] writes them down as they change, and
//! [`restore_downloads`] brings them back, paused, as the app starts.

use libria_domain::{LocalModel, ModelOrigin};

use super::download::bytes_on_disk;
use crate::ApplicationError;
use crate::downloads::{DownloadKey, DownloadQueue};
use crate::ports::{DownloadList, ModelDownloader, ModelLibrary, SavedDownload};

/// Use case: keeps the downloads of `queue` in `list` when one was asked
/// for or left the queue since the last call, so that closing the app
/// does not lose them. Their progress needs no writing: the files on disk
/// hold it. One stopped because its model cannot be run is not kept.
pub fn keep_downloads(
    queue: &mut DownloadQueue,
    list: &mut dyn DownloadList,
) -> Result<(), ApplicationError> {
    if !queue.take_requests_changed() {
        return Ok(());
    }
    let downloads: Vec<SavedDownload> = queue
        .downloads()
        .filter(|download| !download.state().is_refused())
        .map(|download| SavedDownload {
            package: download.package().clone(),
            licence: download.licence().map(str::to_owned),
        })
        .collect();
    list.replace(&downloads)?;
    Ok(())
}

/// Use case, run as the app starts: puts back in `queue` the downloads
/// kept in `list`, paused, with the bytes their files hold on disk. None
/// starts by itself: the app goes online only when the user asks. A
/// download whose model is in the library already is forgotten.
pub fn restore_downloads(
    queue: &mut DownloadQueue,
    list: &mut dyn DownloadList,
    library: &dyn ModelLibrary,
    downloader: &dyn ModelDownloader,
) -> Result<(), ApplicationError> {
    let kept = list.load()?;
    let models = library.list()?;
    let (done, unfinished): (Vec<SavedDownload>, Vec<SavedDownload>) = kept
        .into_iter()
        .partition(|download| is_in_library(download, &models));
    for download in &unfinished {
        let on_disk = bytes_on_disk(downloader, &download.package);
        queue.restore(download.package.clone(), download.licence.clone(), on_disk);
    }
    if !done.is_empty() {
        list.replace(&unfinished)?;
    }
    Ok(())
}

/// Whether one of `models` was downloaded as the model of `download`.
fn is_in_library(download: &SavedDownload, models: &[LocalModel]) -> bool {
    let key = DownloadKey::of(&download.package);
    models.iter().any(|model| match model.origin() {
        ModelOrigin::Downloaded { package, .. } => DownloadKey::of(package) == key,
        ModelOrigin::Imported => false,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use libria_domain::{
        DownloadProgress, LocalModel, ModelFile, ModelFormat, ModelPackage, RemotePackage,
        RepositoryId, Sha256, Timestamp,
    };

    use super::*;
    use crate::downloads::{DownloadState, Ended};
    use crate::fakes::{FakeDownloadList, FakeModelDownloader, FakeModelLibrary};
    use crate::ports::SavedDownload;

    /// The GGUF file `name`, of 4,000 bytes.
    fn remote_file(name: &str) -> RemotePackage {
        let file =
            ModelFile::new(name, 4_000, Sha256::from_hex(&"ab".repeat(32)).unwrap()).unwrap();
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
        }
    }

    fn saved(name: &str, licence: Option<&str>) -> SavedDownload {
        SavedDownload {
            package: remote_file(name),
            licence: licence.map(str::to_owned),
        }
    }

    /// Each download's file name, state and bytes on disk, in order.
    fn downloads(queue: &DownloadQueue) -> Vec<(String, DownloadState, u64)> {
        queue
            .downloads()
            .map(|download| {
                (
                    download.package().package.name().to_owned(),
                    download.state().clone(),
                    download.progress().downloaded_bytes(),
                )
            })
            .collect()
    }

    fn kept(list: &FakeDownloadList) -> Vec<SavedDownload> {
        list.load().unwrap()
    }

    #[test]
    fn the_downloads_asked_for_are_kept_in_order_with_their_licence() {
        let mut queue = DownloadQueue::new();
        let mut list = FakeDownloadList::default();
        queue.request(remote_file("a.gguf"), Some("apache-2.0".to_owned()), 0);
        queue.request(remote_file("b.gguf"), None, 0);

        keep_downloads(&mut queue, &mut list).unwrap();

        assert_eq!(
            kept(&list),
            [saved("a.gguf", Some("apache-2.0")), saved("b.gguf", None)]
        );
    }

    #[test]
    fn a_download_that_leaves_the_queue_leaves_the_list() {
        let mut queue = DownloadQueue::new();
        let mut list = FakeDownloadList::default();
        queue.request(remote_file("a.gguf"), None, 0);
        queue.request(remote_file("b.gguf"), None, 0);
        keep_downloads(&mut queue, &mut list).unwrap();
        let job = queue.start_next().unwrap();
        queue.finish(job.id(), &Ok(Ended::Complete(PathBuf::from("/a.gguf"))));

        keep_downloads(&mut queue, &mut list).unwrap();

        assert_eq!(kept(&list), [saved("b.gguf", None)]);
    }

    #[test]
    fn the_list_is_not_written_while_the_downloads_only_go_on() {
        let mut queue = DownloadQueue::new();
        queue.request(remote_file("a.gguf"), None, 0);
        // What the list holds shows whether it was written again.
        let mut list = FakeDownloadList::holding(&[saved("sentinel.gguf", None)]);
        queue.take_requests_changed();
        let job = queue.start_next().unwrap();
        queue.report_progress(job.id(), DownloadProgress::new(1_000, 4_000).unwrap());

        keep_downloads(&mut queue, &mut list).unwrap();

        assert_eq!(kept(&list), [saved("sentinel.gguf", None)]);
    }

    #[test]
    fn the_downloads_kept_come_back_paused_in_order_with_their_bytes_on_disk() {
        let mut queue = DownloadQueue::new();
        let mut list = FakeDownloadList::holding(&[
            saved("a.gguf", Some("apache-2.0")),
            saved("b.gguf", None),
        ]);
        let a = remote_file("a.gguf").files().next().unwrap();
        let downloader = FakeModelDownloader::default().with_partial_file(&a, 1_500);

        restore_downloads(
            &mut queue,
            &mut list,
            &FakeModelLibrary::default(),
            &downloader,
        )
        .unwrap();

        assert_eq!(
            downloads(&queue),
            [
                ("a.gguf".to_owned(), DownloadState::Paused, 1_500),
                ("b.gguf".to_owned(), DownloadState::Paused, 0),
            ]
        );
        assert_eq!(
            queue.downloads().next().unwrap().licence(),
            Some("apache-2.0")
        );
        assert!(queue.start_next().is_none(), "nothing starts by itself");
    }

    #[test]
    fn a_download_kept_whose_model_is_in_the_library_is_forgotten() {
        let mut queue = DownloadQueue::new();
        let mut list = FakeDownloadList::holding(&[saved("a.gguf", None), saved("b.gguf", None)]);
        let mut library = FakeModelLibrary::default();
        let model = LocalModel::downloaded(
            "/models/a.gguf",
            remote_file("a.gguf"),
            None,
            Timestamp::from_unix_millis(0),
        )
        .unwrap();
        library.add(&model).unwrap();

        restore_downloads(
            &mut queue,
            &mut list,
            &library,
            &FakeModelDownloader::default(),
        )
        .unwrap();

        assert_eq!(
            downloads(&queue),
            [("b.gguf".to_owned(), DownloadState::Paused, 0)]
        );
        assert_eq!(kept(&list), [saved("b.gguf", None)]);
    }
}
