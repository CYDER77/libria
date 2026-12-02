use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

use libria_application::ports::{LibraryError, ModelLibrary};
use libria_domain::{
    LocalModel, ModelFile, ModelFormat, ModelOrigin, RemoteFile, RepositoryId, Sha256, Timestamp,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::database;
use crate::error::StoreError;

/// Keeps the library of model files in the SQLite database file, beside
/// the conversations, so the list outlives the app. The files themselves
/// stay where they are; this adapter reads an imported file's first bytes
/// and deletes a downloaded file when its model is removed.
///
/// It holds a connection of its own to the file. Like the conversation
/// repository, it may move to another thread but is used by one thread at
/// a time.
#[derive(Debug)]
pub struct SqliteModelLibrary {
    connection: Connection,
}

/// The columns of a model, in the order every `SELECT` below lists them.
const COLUMNS: &str =
    "path, size_bytes, added_at, missing, source_repository, file_name, sha256, licence";

impl SqliteModelLibrary {
    /// Opens the database file at `path`, creating it when missing, and
    /// brings its schema up to date. The caller chooses the path (the app
    /// uses the conversations' file), and the folder must exist.
    ///
    /// Fails with [`LibraryError::Storage`] when the file cannot be
    /// opened, is not a SQLite database, or was written by a newer version
    /// of the app.
    pub fn open(path: &Path) -> Result<Self, LibraryError> {
        Ok(Self {
            connection: database::open(path)?,
        })
    }

    fn models(&self) -> Result<Vec<LocalModel>, StoreError> {
        let mut statement = self
            .connection
            .prepare(&format!("SELECT {COLUMNS} FROM models ORDER BY id"))?;
        let rows = statement.query_map([], ModelRow::read)?;
        rows.map(|row| row?.into_model()).collect()
    }

    fn find(&self, path: &Path) -> Result<Option<LocalModel>, StoreError> {
        find(&self.connection, path)
    }

    fn write(&mut self, model: &LocalModel) -> Result<(), StoreError> {
        let (repository, file_name, sha256) = match model.origin() {
            ModelOrigin::Downloaded { file, .. } => (
                Some(file.repository.as_str()),
                Some(file.file.name()),
                Some(file.file.sha256().as_hex()),
            ),
            ModelOrigin::Imported => (None, None, None),
        };
        self.connection.execute(
            &format!(
                "INSERT INTO models ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT (path) DO UPDATE SET \
                     size_bytes = excluded.size_bytes, \
                     added_at = excluded.added_at, \
                     missing = excluded.missing, \
                     source_repository = excluded.source_repository, \
                     file_name = excluded.file_name, \
                     sha256 = excluded.sha256, \
                     licence = excluded.licence"
            ),
            params![
                path_text(model.path())?,
                model.size_bytes(),
                model.added_at().as_unix_millis(),
                model.is_missing(),
                repository,
                file_name,
                sha256,
                model.licence(),
            ],
        )?;
        Ok(())
    }

    /// Takes the model at `path` out of the table and, when the file is
    /// the library's, deletes it, all or nothing: when the file cannot be
    /// deleted, the model stays. Says whether there was a model.
    fn delete(&mut self, path: &Path) -> Result<bool, StoreError> {
        let transaction = self.connection.transaction()?;
        let Some(model) = find(&transaction, path)? else {
            return Ok(false);
        };
        transaction.execute("DELETE FROM models WHERE path = ?1", [path_text(path)?])?;
        if model.file_belongs_to_library() {
            delete_file(model.path())?;
        }
        // Should the commit fail now, the file is gone but the model is
        // still listed; the next reconciliation marks it missing.
        transaction.commit()?;
        Ok(true)
    }

    fn add_imported(
        &mut self,
        path: &Path,
        added_at: Timestamp,
    ) -> Result<LocalModel, LibraryError> {
        if let Some(model) = self.find(path)? {
            return Ok(model);
        }
        let size_bytes = check_model_file(path)?;
        let model = LocalModel::imported(path, size_bytes, added_at)
            .map_err(|_| LibraryError::FileNotFound)?;
        self.write(&model)?;
        Ok(model)
    }

    fn mark_missing_files(&mut self) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        let rows: Vec<(i64, String)> = transaction
            .prepare("SELECT id, path FROM models")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut update = transaction.prepare("UPDATE models SET missing = ?1 WHERE id = ?2")?;
        for (id, path) in rows {
            // Follows links: a link to a model file is the model file.
            let missing = !Path::new(&path).is_file();
            update.execute(params![missing, id])?;
        }
        drop(update);
        transaction.commit()?;
        Ok(())
    }
}

impl ModelLibrary for SqliteModelLibrary {
    fn list(&self) -> Result<Vec<LocalModel>, LibraryError> {
        Ok(self.models()?)
    }

    fn add(&mut self, model: &LocalModel) -> Result<(), LibraryError> {
        Ok(self.write(model)?)
    }

    fn remove(&mut self, path: &Path) -> Result<(), LibraryError> {
        if self.delete(path)? {
            Ok(())
        } else {
            Err(LibraryError::NotInLibrary)
        }
    }

    fn import(&mut self, path: &Path, added_at: Timestamp) -> Result<LocalModel, LibraryError> {
        self.add_imported(path, added_at)
    }

    fn reconcile(&mut self) -> Result<(), LibraryError> {
        Ok(self.mark_missing_files()?)
    }
}

/// The model at `path`, if the table has one.
fn find(connection: &Connection, path: &Path) -> Result<Option<LocalModel>, StoreError> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM models WHERE path = ?1"),
            [path_text(path)?],
            ModelRow::read,
        )
        .optional()?
        .map(ModelRow::into_model)
        .transpose()
}

/// Checks that `path` is a file that can be read and starts like a model
/// file, and gives its size. The format is told by the file's first
/// bytes, never by its name.
fn check_model_file(path: &Path) -> Result<u64, LibraryError> {
    let file = File::open(path).map_err(|_| LibraryError::FileNotFound)?;
    let metadata = file.metadata().map_err(|_| LibraryError::FileNotFound)?;
    // A folder opens on some systems, but is no model file.
    if !metadata.is_file() {
        return Err(LibraryError::FileNotFound);
    }
    let mut start = Vec::with_capacity(ModelFormat::SIGNATURE_LEN);
    // `take` stops at the signature's length; a shorter file simply gives
    // fewer bytes, which no format starts with.
    file.take(ModelFormat::SIGNATURE_LEN as u64)
        .read_to_end(&mut start)
        .map_err(|_| LibraryError::FileNotFound)?;
    match ModelFormat::from_signature(&start) {
        Some(_) => Ok(metadata.len()),
        None => Err(LibraryError::UnsupportedFormat),
    }
}

/// Deletes the file at `path`; a file already gone is no error.
fn delete_file(path: &Path) -> Result<(), StoreError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(StoreError::Delete {
            path: path.to_owned(),
            source: error,
        }),
        _ => Ok(()),
    }
}

/// How a path is stored: as UTF-8 text, readable in any SQLite tool. The
/// paths the app meets come from the window, which only sends UTF-8.
fn path_text(path: &Path) -> Result<&str, StoreError> {
    path.to_str()
        .ok_or_else(|| StoreError::PathNotUtf8(path.to_owned()))
}

/// A row of the `models` table, its columns as SQLite gives them.
struct ModelRow {
    path: String,
    size_bytes: u64,
    added_at: i64,
    missing: bool,
    source_repository: Option<String>,
    file_name: Option<String>,
    sha256: Option<String>,
    licence: Option<String>,
}

impl ModelRow {
    /// Reads the columns in the order [`COLUMNS`] lists them.
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            path: row.get(0)?,
            size_bytes: row.get(1)?,
            added_at: row.get(2)?,
            missing: row.get(3)?,
            source_repository: row.get(4)?,
            file_name: row.get(5)?,
            sha256: row.get(6)?,
            licence: row.get(7)?,
        })
    }

    /// Rebuilds the model, checking the domain's rules on the way.
    fn into_model(self) -> Result<LocalModel, StoreError> {
        let added_at = Timestamp::from_unix_millis(self.added_at);
        // The table's CHECK makes the three source columns all set or all
        // NULL; only an imported file has none.
        let mut model = match (self.source_repository, self.file_name, self.sha256) {
            (Some(repository), Some(name), Some(sha256)) => {
                let source = RemoteFile {
                    repository: RepositoryId::new(&repository)?,
                    file: ModelFile::new(&name, self.size_bytes, Sha256::from_hex(&sha256)?)?,
                };
                LocalModel::downloaded(self.path, source, self.licence, added_at)?
            }
            _ => LocalModel::imported(self.path, self.size_bytes, added_at)?,
        };
        model.set_missing(self.missing);
        Ok(model)
    }
}
