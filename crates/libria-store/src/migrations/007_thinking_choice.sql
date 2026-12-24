-- Migration 7: how hard and how long the model may think in a conversation.
-- A released migration is never edited: change the schema with a new one.

-- Older conversations get what a new one starts with.
ALTER TABLE conversations
    ADD COLUMN reasoning_effort TEXT NOT NULL DEFAULT 'low'
    CHECK (reasoning_effort IN ('low', 'medium', 'high'));

ALTER TABLE conversations
    ADD COLUMN reasoning_limit TEXT NOT NULL DEFAULT 'medium'
    CHECK (reasoning_limit IN ('short', 'medium', 'long'));
