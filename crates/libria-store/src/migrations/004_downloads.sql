-- Migration 4: the downloads the user asked for and that have not ended,
-- kept so that closing the app does not lose them.
-- A released migration is never edited: change the schema with a new one.

CREATE TABLE downloads (
    -- Rows are listed by id: the order in which the downloads were asked.
    id INTEGER PRIMARY KEY,
    -- The catalogue's file: its repository ("owner/name"), its name in the
    -- repository, its size, and the SHA-256 the catalogue gave, as 64
    -- lowercase hexadecimal digits.
    repository TEXT NOT NULL,
    file_name TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    sha256 TEXT NOT NULL,
    -- The licence the repository declared, which the user accepted; NULL
    -- when it declared none.
    licence TEXT,
    -- A file is downloaded once at a time.
    UNIQUE (repository, file_name)
) STRICT;
