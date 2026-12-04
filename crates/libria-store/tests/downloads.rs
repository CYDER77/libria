//! What the SQLite list of downloads does beyond the `DownloadList`
//! contract: it outlives the connection, in the same file as the
//! conversations and the library.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use libria_application::ports::{DownloadList, ModelLibrary, SavedDownload};
use libria_domain::{ModelFile, ModelFormat, ModelPackage, RemotePackage, RepositoryId, Sha256};
use libria_store::{SqliteDownloadList, SqliteModelLibrary};
use tempfile::TempDir;

fn qwen() -> SavedDownload {
    let file = ModelFile::new(
        "qwen2.5-0.5b-instruct-q4_k_m.gguf",
        491_400_032,
        Sha256::from_hex(&"ab".repeat(32)).unwrap(),
    )
    .unwrap();
    SavedDownload {
        package: RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
        },
        licence: Some("apache-2.0".to_owned()),
    }
}

#[test]
fn the_downloads_kept_outlive_the_connection() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("libria.db");
    let mut list = SqliteDownloadList::open(&path).unwrap();
    list.replace(&[qwen()]).unwrap();
    drop(list);

    let reopened = SqliteDownloadList::open(&path).unwrap();

    assert_eq!(reopened.load(), Ok(vec![qwen()]));
}

#[test]
fn the_list_shares_its_file_with_the_library() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("libria.db");
    let library = SqliteModelLibrary::open(&path).unwrap();
    let mut list = SqliteDownloadList::open(&path).unwrap();

    list.replace(&[qwen()]).unwrap();

    assert_eq!(library.list(), Ok(vec![]));
    assert_eq!(list.load(), Ok(vec![qwen()]));
}
