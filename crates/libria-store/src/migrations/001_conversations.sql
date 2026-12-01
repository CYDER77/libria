-- Migration 1: conversations and their messages.
-- A released migration is never edited: change the schema with a new one.
-- STRICT tables refuse a value of the wrong type instead of storing it
-- anyway, as SQLite otherwise does.

CREATE TABLE conversations (
    -- The conversation's UUID, as hyphenated lowercase text.
    id TEXT PRIMARY KEY NOT NULL,
    -- NULL until the user chose a title or wrote a first message.
    title TEXT,
    -- Times are milliseconds since the Unix epoch.
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- The display name of the model that last replied, NULL if none did.
    last_model_name TEXT,
    -- NULL when the conversation has no system prompt.
    system_prompt TEXT,
    -- 1 when the model was writing a reply at the time of the save.
    replying INTEGER NOT NULL CHECK (replying IN (0, 1))
) STRICT;

-- The list of conversations is sorted on the last update.
CREATE INDEX conversations_by_update ON conversations (updated_at DESC);

CREATE TABLE messages (
    -- Deleting a conversation deletes its messages (foreign keys must be
    -- on for the connection, which the store does when it opens the file).
    conversation_id TEXT NOT NULL
        REFERENCES conversations (id) ON DELETE CASCADE,
    -- The message's place in its conversation, from 0.
    position INTEGER NOT NULL,
    -- The system prompt is a column of the conversation, never a message.
    role TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    text TEXT NOT NULL,
    -- 1 for a reply the model was stopped before finishing.
    interrupted INTEGER NOT NULL CHECK (interrupted IN (0, 1)),
    PRIMARY KEY (conversation_id, position)
) STRICT;
