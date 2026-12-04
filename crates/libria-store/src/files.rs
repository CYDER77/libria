//! The files of a downloaded model, or of a download, each in a table of
//! its own (`model_files`, `download_files`) with the same columns: each
//! file's name, size and checksum, in order, the main one first. And how a
//! model's format is written.

use libria_domain::{Checksum, GitBlobSha1, ModelFile, ModelFormat, Sha256};
use rusqlite::{Connection, params};

use crate::error::StoreError;

/// The statements of one table of files, whose rows belong to a row of
/// another table: a model, or a download.
pub(crate) struct FileTable {
    /// Selects the name, size, SHA-256 and Git blob id of the files of
    /// the owner `?1`, in order.
    select: &'static str,
    /// Inserts a file: owner, position, name, size, SHA-256, Git blob id.
    insert: &'static str,
    /// Deletes every file of the owner `?1`.
    delete: &'static str,
}

/// The files the library wrote for a downloaded model.
pub(crate) const MODEL_FILES: FileTable = FileTable {
    select: "SELECT name, size_bytes, sha256, git_blob_sha1 FROM model_files \
             WHERE model_id = ?1 ORDER BY position",
    insert: "INSERT INTO model_files \
             (model_id, position, name, size_bytes, sha256, git_blob_sha1) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    delete: "DELETE FROM model_files WHERE model_id = ?1",
};

/// The files a download fetches.
pub(crate) const DOWNLOAD_FILES: FileTable = FileTable {
    select: "SELECT name, size_bytes, sha256, git_blob_sha1 FROM download_files \
             WHERE download_id = ?1 ORDER BY position",
    insert: "INSERT INTO download_files \
             (download_id, position, name, size_bytes, sha256, git_blob_sha1) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    delete: "DELETE FROM download_files WHERE download_id = ?1",
};

/// The files of `owner` in `table`, in order, checking the domain's
/// rules on the way.
pub(crate) fn read(
    connection: &Connection,
    table: &FileTable,
    owner: i64,
) -> Result<Vec<ModelFile>, StoreError> {
    let mut statement = connection.prepare_cached(table.select)?;
    let rows = statement.query_map([owner], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, u64>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    rows.map(|row| {
        let (name, size_bytes, sha256, git_blob_sha1) = row?;
        let checksum = checksum(sha256.as_deref(), git_blob_sha1.as_deref())?;
        Ok(ModelFile::new(&name, size_bytes, checksum)?)
    })
    .collect()
}

/// Writes `files` as those of `owner` in `table`, in place of any it had.
pub(crate) fn replace(
    connection: &Connection,
    table: &FileTable,
    owner: i64,
    files: &[ModelFile],
) -> Result<(), StoreError> {
    connection.execute(table.delete, [owner])?;
    let mut insert = connection.prepare_cached(table.insert)?;
    for (position, file) in (0_i64..).zip(files) {
        let (sha256, git_blob_sha1) = match file.checksum() {
            Checksum::Sha256(sha256) => (Some(sha256.as_hex()), None),
            Checksum::GitBlobSha1(blob) => (None, Some(blob.as_hex())),
        };
        insert.execute(params![
            owner,
            position,
            file.name(),
            file.size_bytes(),
            sha256,
            git_blob_sha1,
        ])?;
    }
    Ok(())
}

/// The checksum held by a file's two checksum columns, exactly one of
/// which the table's CHECK lets be set.
fn checksum(sha256: Option<&str>, git_blob_sha1: Option<&str>) -> Result<Checksum, StoreError> {
    match (sha256, git_blob_sha1) {
        (Some(sha256), None) => Ok(Sha256::from_hex(sha256)?.into()),
        (None, Some(blob)) => Ok(GitBlobSha1::from_hex(blob)?.into()),
        _ => Err(StoreError::BrokenRule(
            libria_domain::DomainError::InvalidChecksum,
        )),
    }
}

/// How a model's format is written in the `format` columns.
pub(crate) fn format_text(format: ModelFormat) -> &'static str {
    match format {
        ModelFormat::Gguf => "gguf",
        ModelFormat::Safetensors => "safetensors",
    }
}

/// The format written as `text` in a `format` column.
pub(crate) fn parse_format(text: &str) -> Result<ModelFormat, StoreError> {
    match text {
        "gguf" => Ok(ModelFormat::Gguf),
        "safetensors" => Ok(ModelFormat::Safetensors),
        other => Err(StoreError::UnknownFormat(other.to_owned())),
    }
}
