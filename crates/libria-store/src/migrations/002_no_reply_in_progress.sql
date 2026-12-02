-- Migration 2: a stored conversation is always between turns.
-- A released migration is never edited: change the schema with a new one.
-- Migration 1 kept whether a reply was in progress at the time of the
-- save. That reply cannot go on after a restart, since whatever was
-- writing it is gone, and a conversation still marked as replying would
-- refuse every new message, so the flag is dropped: a conversation saved
-- in the middle of a reply loads back ready for the next message.

ALTER TABLE conversations DROP COLUMN replying;
