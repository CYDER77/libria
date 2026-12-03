-- Migration 3: the library of model files on the user's disk.
-- A released migration is never edited: change the schema with a new one.

CREATE TABLE models (
    -- Rows are listed by id: the order in which the models were added. A
    -- model added again at the same path keeps its row, so its place.
    id INTEGER PRIMARY KEY,
    -- Where the file is: a model is known by its path. UTF-8 text.
    path TEXT NOT NULL UNIQUE,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    -- Milliseconds since the Unix epoch.
    added_at INTEGER NOT NULL,
    -- 1 when the file was gone the last time the library looked.
    missing INTEGER NOT NULL CHECK (missing IN (0, 1)),
    -- The catalogue file a downloaded model came from: its repository
    -- ("owner/name"), its name in the repository, and the SHA-256 the
    -- catalogue gave, as 64 lowercase hexadecimal digits. All three are
    -- NULL for a file the user imported, whose file the library never
    -- deletes.
    source_repository TEXT,
    file_name TEXT,
    sha256 TEXT,
    -- The licence the repository declared, as the catalogue names it; NULL
    -- when it declared none, and for an imported file.
    licence TEXT,
    CHECK ((source_repository IS NULL) = (file_name IS NULL)
       AND (file_name IS NULL) = (sha256 IS NULL)),
    CHECK (licence IS NULL OR source_repository IS NOT NULL)
) STRICT;
