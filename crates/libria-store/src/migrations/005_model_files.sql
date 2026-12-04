-- Migration 5: models made of several files, such as a safetensors
-- model's folder, and files checked by their Git blob id rather than a
-- SHA-256. The files of a downloaded model, and of a download, move to
-- tables of their own; the tables they leave are rebuilt without them,
-- keeping their ids, hence their order. Every model and download kept so
-- far is a GGUF file.
-- A released migration is never edited: change the schema with a new one.

CREATE TABLE models_new (
    -- Rows are listed by id: the order in which the models were added. A
    -- model added again at the same path keeps its row, so its place.
    id INTEGER PRIMARY KEY,
    -- Where the model is, a file or a folder: a model is known by its
    -- path. UTF-8 text.
    path TEXT NOT NULL UNIQUE,
    format TEXT NOT NULL CHECK (format IN ('gguf', 'safetensors')),
    -- For a folder, the size of all its files.
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    -- Milliseconds since the Unix epoch.
    added_at INTEGER NOT NULL,
    -- 1 when the file or folder was gone the last time the library looked.
    missing INTEGER NOT NULL CHECK (missing IN (0, 1)),
    -- The repository ("owner/name") a downloaded model came from, whose
    -- files are in model_files; NULL for a model the user imported, whose
    -- files the library never deletes.
    source_repository TEXT,
    -- The licence the repository declared, as the catalogue names it; NULL
    -- when it declared none, and for an imported model.
    licence TEXT,
    CHECK (licence IS NULL OR source_repository IS NOT NULL)
) STRICT;

INSERT INTO models_new (id, path, format, size_bytes, added_at, missing, source_repository, licence)
    SELECT id, path, 'gguf', size_bytes, added_at, missing, source_repository, licence
    FROM models;

-- The files the library wrote for a downloaded model, in order, the main
-- one first. It refers to models_new, which becomes models below: renaming
-- a table updates the references to it, whereas dropping the old models
-- table would delete the rows referring to it.
CREATE TABLE model_files (
    model_id INTEGER NOT NULL REFERENCES models_new (id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    -- The file's path in its repository.
    name TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    -- The checksum the catalogue gave, as lowercase hexadecimal digits:
    -- a SHA-256 (64 digits) for a file kept with Git LFS, a Git blob id
    -- (40 digits) for a small file kept in Git. Exactly one is set.
    sha256 TEXT,
    git_blob_sha1 TEXT,
    CHECK ((sha256 IS NULL) <> (git_blob_sha1 IS NULL)),
    PRIMARY KEY (model_id, position)
) STRICT;

INSERT INTO model_files (model_id, position, name, size_bytes, sha256)
    SELECT id, 0, file_name, size_bytes, sha256
    FROM models
    WHERE source_repository IS NOT NULL;

DROP TABLE models;
ALTER TABLE models_new RENAME TO models;

CREATE TABLE downloads_new (
    -- Rows are listed by id: the order in which the downloads were asked.
    id INTEGER PRIMARY KEY,
    -- The catalogue's repository ("owner/name") the model comes from.
    repository TEXT NOT NULL,
    format TEXT NOT NULL CHECK (format IN ('gguf', 'safetensors')),
    -- The licence the repository declared, which the user accepted; NULL
    -- when it declared none.
    licence TEXT
) STRICT;

INSERT INTO downloads_new (id, repository, format, licence)
    SELECT id, repository, 'gguf', licence
    FROM downloads;

-- The files a download fetches, in order, the main one first: the same
-- columns as model_files.
CREATE TABLE download_files (
    download_id INTEGER NOT NULL REFERENCES downloads_new (id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    name TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    sha256 TEXT,
    git_blob_sha1 TEXT,
    CHECK ((sha256 IS NULL) <> (git_blob_sha1 IS NULL)),
    PRIMARY KEY (download_id, position)
) STRICT;

INSERT INTO download_files (download_id, position, name, size_bytes, sha256)
    SELECT id, 0, file_name, size_bytes, sha256
    FROM downloads;

DROP TABLE downloads;
ALTER TABLE downloads_new RENAME TO downloads;
