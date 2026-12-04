use std::path::Path;

use libria_application::ports::{DownloadList, DownloadListError, SavedDownload};
use libria_domain::{ModelPackage, RemotePackage, RepositoryId};
use rusqlite::{Connection, Row, params};

use crate::database;
use crate::error::StoreError;
use crate::files::{self, DOWNLOAD_FILES};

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

/// The columns of a download, in the order every `SELECT` below lists
/// them.
const COLUMNS: &str = "id, repository, format, licence";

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
        let rows: Vec<DownloadRow> = statement
            .query_map([], DownloadRow::read)?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(|row| row.into_download(&self.connection))
            .collect()
    }

    /// Writes `downloads`, with their files, in place of the table's rows,
    /// all or nothing.
    fn write_all(&mut self, downloads: &[SavedDownload]) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        // Their files' rows go with them (ON DELETE CASCADE).
        transaction.execute("DELETE FROM downloads", [])?;
        let mut insert = transaction.prepare(
            "INSERT INTO downloads (repository, format, licence) VALUES (?1, ?2, ?3) \
             RETURNING id",
        )?;
        for download in downloads {
            let package = &download.package;
            let id: i64 = insert.query_row(
                params![
                    package.repository.as_str(),
                    files::format_text(package.package.format()),
                    download.licence,
                ],
                |row| row.get(0),
            )?;
            files::replace(&transaction, &DOWNLOAD_FILES, id, package.package.files())?;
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
    id: i64,
    repository: String,
    format: String,
    licence: Option<String>,
}

impl DownloadRow {
    /// Reads the columns in the order [`COLUMNS`] lists them.
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            repository: row.get(1)?,
            format: row.get(2)?,
            licence: row.get(3)?,
        })
    }

    /// Rebuilds the download, with its files read from `connection`,
    /// checking the domain's rules on the way.
    fn into_download(self, connection: &Connection) -> Result<SavedDownload, StoreError> {
        let files = files::read(connection, &DOWNLOAD_FILES, self.id)?;
        let package = RemotePackage {
            repository: RepositoryId::new(&self.repository)?,
            package: ModelPackage::new(files::parse_format(&self.format)?, files)?,
        };
        Ok(SavedDownload {
            package,
            licence: self.licence,
        })
    }
}
