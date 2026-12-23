-- Migration 6: a reply's reasoning apart from its answer, why a reply was
-- cut, and whether the model may think in a conversation.
-- A released migration is never edited: change the schema with a new one.

-- 1 when the model may think before it answers, as it did until now.
ALTER TABLE conversations
    ADD COLUMN thinking INTEGER NOT NULL DEFAULT 1 CHECK (thinking IN (0, 1));

CREATE TABLE messages_new (
    -- Deleting a conversation deletes its messages (foreign keys must be
    -- on for the connection, which the store does when it opens the file).
    conversation_id TEXT NOT NULL
        REFERENCES conversations (id) ON DELETE CASCADE,
    -- The message's place in its conversation, from 0.
    position INTEGER NOT NULL,
    -- The system prompt is a column of the conversation, never a message.
    role TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    -- Empty only for a reply cut while the model still thought.
    text TEXT NOT NULL,
    -- What the model thought before it answered; NULL when it did not.
    reasoning TEXT,
    -- Why the model did not finish a reply; NULL when it did: the user or
    -- an error stopped it, it had as many tokens as a reply may have, or
    -- the conversation filled the context window.
    interruption TEXT
        CHECK (interruption IN ('stopped', 'max_tokens', 'full_context')),
    -- The limit met, in tokens, when a limit cut the reply.
    limit_tokens INTEGER CHECK (limit_tokens >= 0),
    PRIMARY KEY (conversation_id, position),
    CHECK (role = 'assistant' OR (reasoning IS NULL AND interruption IS NULL)),
    CHECK ((limit_tokens IS NOT NULL)
        = (interruption IS NOT NULL AND interruption <> 'stopped'))
) STRICT;

INSERT INTO messages_new (conversation_id, position, role, text, interruption)
    SELECT conversation_id, position, role, text,
           CASE interrupted WHEN 1 THEN 'stopped' END
    FROM messages;

DROP TABLE messages;
ALTER TABLE messages_new RENAME TO messages;

-- Until now a reply was kept with its reasoning first, between <think> tags,
-- the second one missing when the reply was cut before it. The reasoning of
-- those replies moves to its own column. Without an answer left, a reply is
-- one that was cut, whatever was recorded. char(9, 10, 13, 32) is the
-- whitespace around the tags; a reply with nothing in either part is left
-- as it is.
WITH
    opened AS (
        SELECT conversation_id, position,
               substr(ltrim(text, char(9, 10, 13, 32)), length('<think>') + 1) AS rest
        FROM messages
        WHERE role = 'assistant'
          AND substr(ltrim(text, char(9, 10, 13, 32)), 1, length('<think>')) = '<think>'
    ),
    split AS (
        SELECT conversation_id, position,
               trim(
                   CASE instr(rest, '</think>')
                       WHEN 0 THEN rest
                       ELSE substr(rest, 1, instr(rest, '</think>') - 1)
                   END,
                   char(9, 10, 13, 32)
               ) AS reasoning,
               CASE instr(rest, '</think>')
                   WHEN 0 THEN ''
                   ELSE ltrim(
                       substr(rest, instr(rest, '</think>') + length('</think>')),
                       char(9, 10, 13, 32)
                   )
               END AS answer
        FROM opened
    )
UPDATE messages
SET text = split.answer,
    reasoning = nullif(split.reasoning, ''),
    interruption = CASE split.answer WHEN '' THEN 'stopped' ELSE interruption END
FROM split
WHERE messages.conversation_id = split.conversation_id
  AND messages.position = split.position
  AND (split.answer <> '' OR split.reasoning <> '');
