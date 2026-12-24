use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

use libria_application::ports::{LibraryError, ModelLibrary};
use libria_domain::{
    EngineAbilities, HeaderFacts, LocalModel, ModelFormat, ModelOrigin, ModelPackage, Reason,
    RemotePackage, RepositoryId, Timestamp, other_parts,
};
use libria_gguf::{GgufError, HeaderReading, read_header};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::database;
use crate::error::StoreError;
use crate::files::{self, MODEL_FILES};

/// Keeps the library of models in the SQLite database file, beside the
/// conversations, so the list outlives the app: GGUF files and
/// safetensors folders, with the files of each downloaded one. The files
/// themselves stay where they are; this adapter reads an imported file's
/// header, or an imported folder's file names, and deletes the files it
/// downloaded when their model is removed.
///
/// It holds a connection of its own to the file. Like the conversation
/// repository, it may move to another thread but is used by one thread at
/// a time.
#[derive(Debug)]
pub struct SqliteModelLibrary {
    connection: Connection,
}

/// The columns of a model, in the order every `SELECT` below lists them.
const COLUMNS: &str = "id, path, format, size_bytes, added_at, missing, source_repository, licence";

/// The columns a model is written with: [`COLUMNS`] but its id.
const WRITTEN_COLUMNS: &str =
    "path, format, size_bytes, added_at, missing, source_repository, licence";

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
        let rows: Vec<ModelRow> = statement
            .query_map([], ModelRow::read)?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(|row| row.into_model(&self.connection))
            .collect()
    }

    fn find(&self, path: &Path) -> Result<Option<LocalModel>, StoreError> {
        find(&self.connection, path)
    }

    /// Writes `model` and its files, all or nothing, in place of the model
    /// at its path if there is one, which keeps its row.
    fn write(&mut self, model: &LocalModel) -> Result<(), StoreError> {
        let (repository, files) = match model.origin() {
            ModelOrigin::Downloaded { package, .. } => {
                (Some(package.repository.as_str()), package.package.files())
            }
            ModelOrigin::Imported => (None, &[][..]),
        };
        let transaction = self.connection.transaction()?;
        let id: i64 = transaction.query_row(
            &format!(
                "INSERT INTO models ({WRITTEN_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT (path) DO UPDATE SET \
                     format = excluded.format, \
                     size_bytes = excluded.size_bytes, \
                     added_at = excluded.added_at, \
                     missing = excluded.missing, \
                     source_repository = excluded.source_repository, \
                     licence = excluded.licence \
                 RETURNING id"
            ),
            params![
                path_text(model.path())?,
                files::format_text(model.format()),
                model.size_bytes(),
                model.added_at().as_unix_millis(),
                model.is_missing(),
                repository,
                model.licence(),
            ],
            |row| row.get(0),
        )?;
        files::replace(&transaction, &MODEL_FILES, id, files)?;
        transaction.commit()?;
        Ok(())
    }

    /// Takes the model at `path` out of the table and deletes the files
    /// the library wrote for it, then a safetensors model's folder when
    /// nothing else is left in it. When a file cannot be deleted, the
    /// model stays, and removing it again deletes what is left. Says
    /// whether there was a model.
    fn delete(&mut self, path: &Path) -> Result<bool, StoreError> {
        let transaction = self.connection.transaction()?;
        let Some(model) = find(&transaction, path)? else {
            return Ok(false);
        };
        // Its files' rows go with it (ON DELETE CASCADE).
        transaction.execute("DELETE FROM models WHERE path = ?1", [path_text(path)?])?;
        for file in model.files_written() {
            delete_file(&file)?;
        }
        if model.file_belongs_to_library() && model.format() == ModelFormat::Safetensors {
            delete_empty_folder(model.path())?;
        }
        // Should the commit fail now, the files are gone but the model is
        // still listed; the next reconciliation marks it missing.
        transaction.commit()?;
        Ok(true)
    }

    fn add_imported(
        &mut self,
        path: &Path,
        added_at: Timestamp,
        gguf_engine: &EngineAbilities,
    ) -> Result<LocalModel, LibraryError> {
        if let Some(model) = self.find(path)? {
            return Ok(model);
        }
        let metadata = fs::metadata(path).map_err(|_| LibraryError::FileNotFound)?;
        let (format, size_bytes) = if metadata.is_dir() {
            (ModelFormat::Safetensors, check_model_folder(path)?)
        } else {
            (ModelFormat::Gguf, check_model_file(path, gguf_engine)?)
        };
        let model = LocalModel::imported(path, size_bytes, format, added_at)
            .map_err(|_| LibraryError::FileNotFound)?;
        self.write(&model)?;
        Ok(model)
    }

    fn mark_missing_files(&mut self) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        let rows: Vec<(i64, String, String)> = transaction
            .prepare("SELECT id, path, format FROM models")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<_, _>>()?;
        let mut update = transaction.prepare("UPDATE models SET missing = ?1 WHERE id = ?2")?;
        for (id, path, format) in rows {
            // Follows links: a link to a model is the model.
            let missing = match files::parse_format(&format)? {
                ModelFormat::Gguf => !Path::new(&path).is_file(),
                ModelFormat::Safetensors => !Path::new(&path).is_dir(),
            };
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

    fn import(
        &mut self,
        path: &Path,
        added_at: Timestamp,
        gguf_engine: &EngineAbilities,
    ) -> Result<LocalModel, LibraryError> {
        self.add_imported(path, added_at, gguf_engine)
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
        .map(|row| row.into_model(connection))
        .transpose()
}

/// Checks that `path` is a file that can be read and holds a GGUF model
/// `gguf_engine` can chat with, as far as its header tells, and gives its
/// size. The format is told by the file's content, never by its name.
///
/// The parts of a split model are, as the engine loads it from the first
/// and finds the others by their names: all are checked, and count in the
/// size.
fn check_model_file(path: &Path, gguf_engine: &EngineAbilities) -> Result<u64, LibraryError> {
    let (header, mut size_bytes) = read_gguf_file(path)?;
    if let Some(reason) = header.refusal(gguf_engine, size_bytes) {
        return Err(LibraryError::Unusable(reason));
    }
    for part in other_parts(path) {
        size_bytes += check_part(&part, gguf_engine).map_err(LibraryError::Unusable)?;
    }
    Ok(size_bytes)
}

/// Checks that `path` is a later part of a split model that `gguf_engine`
/// can read, and gives its size.
fn check_part(path: &Path, gguf_engine: &EngineAbilities) -> Result<u64, Reason> {
    let (header, size_bytes) = read_gguf_file(path).map_err(|error| match error {
        LibraryError::FileNotFound => {
            Reason::MissingFiles(path.file_name().map(|name| name.to_string_lossy().into()))
        }
        _ => Reason::DamagedFile,
    })?;
    match header.part_refusal(gguf_engine, size_bytes) {
        Some(reason) => Err(reason),
        None => Ok(size_bytes),
    }
}

/// What the header of the GGUF file at `path` says, and the file's size.
fn read_gguf_file(path: &Path) -> Result<(HeaderFacts, u64), LibraryError> {
    let mut file = File::open(path).map_err(|_| LibraryError::FileNotFound)?;
    let metadata = file.metadata().map_err(|_| LibraryError::FileNotFound)?;
    // A folder opens on some systems, but is no model file.
    if !metadata.is_file() {
        return Err(LibraryError::FileNotFound);
    }
    Ok((gguf_header(&mut file)?, metadata.len()))
}

/// How much of a file is read first to find its header, in bytes: all of a
/// small model's.
const FIRST_PIECE: u64 = 1024 * 1024;

/// What the header of the GGUF file `file` says, read from its start a
/// piece at a time: how long a header is, only reading it tells.
fn gguf_header(file: &mut File) -> Result<HeaderFacts, LibraryError> {
    const SIGNATURE_LENGTH: usize = 4;
    let mut start = Vec::new();
    let mut wanted = FIRST_PIECE;
    loop {
        let read = file
            .take(wanted)
            .read_to_end(&mut start)
            .map_err(|_| LibraryError::FileNotFound)?;
        match read_header(&start) {
            Ok(HeaderReading::Facts(facts)) => return Ok(facts),
            // As much again as there is, to get there in a few steps.
            Ok(HeaderReading::MoreNeeded(more)) if read > 0 => {
                wanted = more.max(start.len() as u64);
            }
            Err(GgufError::NotGguf) => return Err(LibraryError::UnsupportedFormat),
            Ok(HeaderReading::MoreNeeded(_)) if start.len() < SIGNATURE_LENGTH => {
                return Err(LibraryError::UnsupportedFormat);
            }
            // The file ended before its header did, or the header makes no
            // sense.
            Ok(HeaderReading::MoreNeeded(_)) | Err(_) => {
                return Err(LibraryError::Unusable(Reason::DamagedFile));
            }
        }
    }
}

/// Checks that `path` is a folder that can be read and holds a safetensors
/// model, told by its files' names (see
/// [`ModelFormat::from_folder_files`]), and gives the size of the files
/// directly in it.
fn check_model_folder(path: &Path) -> Result<u64, LibraryError> {
    let entries = fs::read_dir(path).map_err(|_| LibraryError::FileNotFound)?;
    let mut names = Vec::new();
    let mut size_bytes = 0;
    for entry in entries {
        let entry = entry.map_err(|_| LibraryError::FileNotFound)?;
        // Follows links, as a Hugging Face cache's snapshot is made of
        // links to its files.
        let Ok(metadata) = fs::metadata(entry.path()) else {
            continue;
        };
        if metadata.is_file() {
            size_bytes += metadata.len();
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    match ModelFormat::from_folder_files(names.iter().map(String::as_str)) {
        Some(_) => Ok(size_bytes),
        None => Err(LibraryError::UnsupportedFormat),
    }
}

/// Deletes the folder at `path` when it is empty; one that still holds
/// something, or is already gone, is no error.
fn delete_empty_folder(path: &Path) -> Result<(), StoreError> {
    match fs::remove_dir(path) {
        Err(error)
            if !matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Err(StoreError::Delete {
                path: path.to_owned(),
                source: error,
            })
        }
        _ => Ok(()),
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
    id: i64,
    path: String,
    format: String,
    size_bytes: u64,
    added_at: i64,
    missing: bool,
    source_repository: Option<String>,
    licence: Option<String>,
}

impl ModelRow {
    /// Reads the columns in the order [`COLUMNS`] lists them.
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            path: row.get(1)?,
            format: row.get(2)?,
            size_bytes: row.get(3)?,
            added_at: row.get(4)?,
            missing: row.get(5)?,
            source_repository: row.get(6)?,
            licence: row.get(7)?,
        })
    }

    /// Rebuilds the model, with the files of a downloaded one read from
    /// `connection`, checking the domain's rules on the way.
    fn into_model(self, connection: &Connection) -> Result<LocalModel, StoreError> {
        let added_at = Timestamp::from_unix_millis(self.added_at);
        let format = files::parse_format(&self.format)?;
        // Only an imported model has no repository.
        let mut model = match self.source_repository {
            Some(repository) => {
                let files = files::read(connection, &MODEL_FILES, self.id)?;
                let source = RemotePackage {
                    repository: RepositoryId::new(&repository)?,
                    package: ModelPackage::new(format, files)?,
                };
                LocalModel::downloaded(self.path, source, self.licence, added_at)?
            }
            None => LocalModel::imported(self.path, self.size_bytes, format, added_at)?,
        };
        model.set_missing(self.missing);
        Ok(model)
    }
}
