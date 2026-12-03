use std::path::Path;

use libria_application::ports::{DownloadList, DownloadListError, SavedDownload};
use libria_domain::{ModelFile, RemoteFile, RepositoryId, Sha256};
use rusqlite::{Connection, Row, params};

use crate::database;
use crate::error::StoreError;

/// Keeps the downloads the user asked for and that have not ended in the
/// SQLite database file, beside the conversations and the library, so
/// that closing the app does not lose them.
///
/// It holds a connection of its own to the file. Like the other adapters
/// of this crate, it may move to another thread but is used by one thread
/// at a time.
#[derive(Debug)]
pub struct SqliteDownloadList {
    connection: Connection,
}

/// The columns of a download, in the order every statement below lists
/// them.
const COLUMNS: &str = "repository, file_name, size_bytes, sha256, licence";

impl SqliteDownloadList {
    /// Opens the database file at `path`, creating it when missing, and
    /// brings its schema up to date. The caller chooses the path (the app
    /// uses the conversations' file), and the folder must exist.
    ///
    /// Fails with [`DownloadListError::Storage`] when the file cannot be
    /// opened, is not a SQLite database, or was written by a newer version
    /// of the app.
    pub fn open(path: &Path) -> Result<Self, DownloadListError> {
        Ok(Self {
            connection: database::open(path)?,
        })
    }

    fn downloads(&self) -> Result<Vec<SavedDownload>, StoreError> {
        let mut statement = self
            .connection
            .prepare(&format!("SELECT {COLUMNS} FROM downloads ORDER BY id"))?;
        let rows = statement.query_map([], DownloadRow::read)?;
        rows.map(|row| row?.into_download()).collect()
    }

    /// Writes `downloads` in place of the table's rows, all or nothing.
    fn write_all(&mut self, downloads: &[SavedDownload]) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM downloads", [])?;
        let mut insert = transaction.prepare(&format!(
            "INSERT INTO downloads ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5)"
        ))?;
        for download in downloads {
            let file = &download.file;
            insert.execute(params![
                file.repository.as_str(),
                file.file.name(),
                file.file.size_bytes(),
                file.file.sha256().as_hex(),
                download.licence,
            ])?;
        }
        drop(insert);
        transaction.commit()?;
        Ok(())
    }
}

impl DownloadList for SqliteDownloadList {
    fn load(&self) -> Result<Vec<SavedDownload>, DownloadListError> {
        Ok(self.downloads()?)
    }

    fn replace(&mut self, downloads: &[SavedDownload]) -> Result<(), DownloadListError> {
        Ok(self.write_all(downloads)?)
    }
}

/// A row of the `downloads` table, its columns as SQLite gives them.
struct DownloadRow {
    repository: String,
    file_name: String,
    size_bytes: u64,
    sha256: String,
    licence: Option<String>,
}

impl DownloadRow {
    /// Reads the columns in the order [`COLUMNS`] lists them.
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            repository: row.get(0)?,
            file_name: row.get(1)?,
            size_bytes: row.get(2)?,
            sha256: row.get(3)?,
            licence: row.get(4)?,
        })
    }

    /// Rebuilds the download, checking the domain's rules on the way.
    fn into_download(self) -> Result<SavedDownload, StoreError> {
        let file = RemoteFile {
            repository: RepositoryId::new(&self.repository)?,
            file: ModelFile::new(
                &self.file_name,
                self.size_bytes,
                Sha256::from_hex(&self.sha256)?,
            )?,
        };
        Ok(SavedDownload {
            file,
            licence: self.licence,
        })
    }
}
