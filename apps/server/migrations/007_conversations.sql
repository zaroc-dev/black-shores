-- Persistent owner–coordinator conversations (H1, H4, ADR-0021).
-- A thread owns one provider session. `/new` archives the primary thread and opens a
-- new one with a fresh session; replies always return to the thread that asked.

CREATE TABLE conversation_thread (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    kind text NOT NULL CHECK (kind IN ('primary', 'dedicated')),
    title text NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 200),
    provider_session_id text NOT NULL UNIQUE DEFAULT 'blackshores-' || gen_random_uuid()::text,
    -- A dedicated thread may continue from a message of another thread; its first provider
    -- turn receives that thread's history up to and including the source message.
    source_thread_id text REFERENCES conversation_thread,
    source_seq integer,
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK ((source_thread_id IS NULL) = (source_seq IS NULL))
);
CREATE UNIQUE INDEX one_active_primary ON conversation_thread(workspace_id)
    WHERE kind = 'primary' AND archived_at IS NULL;

CREATE TABLE conversation_message (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    thread_id text NOT NULL REFERENCES conversation_thread,
    seq integer NOT NULL CHECK (seq > 0),
    role text NOT NULL CHECK (role IN ('owner', 'coordinator')),
    author_id text REFERENCES actor,
    text text NOT NULL CHECK (char_length(text) BETWEEN 1 AND 100000),
    -- Owner messages: queued -> delivering -> delivered | failed. Replies: received.
    state text NOT NULL CHECK (state IN ('queued', 'delivering', 'delivered', 'failed', 'received')),
    reply_to text REFERENCES conversation_message,
    provider_run_id text,
    adapter text,
    -- The provider idempotency key is `<id>:<generation>`; an explicit retry of a failed
    -- message bumps the generation so it is not answered with the failed run again.
    delivery_generation integer NOT NULL DEFAULT 0,
    attempts integer NOT NULL DEFAULT 0,
    next_attempt_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    delivering_since timestamptz,
    error text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (thread_id, seq),
    CHECK ((role = 'owner') = (state <> 'received')),
    CHECK (role = 'owner' OR reply_to IS NOT NULL)
);
CREATE UNIQUE INDEX one_reply_per_message ON conversation_message(reply_to)
    WHERE reply_to IS NOT NULL;
CREATE INDEX conversation_outbox ON conversation_message(next_attempt_at)
    WHERE state IN ('queued', 'delivering');

-- Every installation starts with an empty primary conversation.
INSERT INTO conversation_thread(workspace_id, kind, title)
SELECT id, 'primary', 'Home' FROM local_workspace;

-- Development fixtures: the read-only transcripts previously served from code.
DO $$
DECLARE
    ws uuid;
BEGIN
    IF coalesce(current_setting('bs.keep_fixtures', true), '') <> 'on' THEN
        RETURN;
    END IF;
    SELECT id INTO ws FROM local_workspace;
    UPDATE conversation_thread SET id = 'primary', provider_session_id = 'fixture-primary'
        WHERE kind = 'primary';
    INSERT INTO conversation_thread(id, workspace_id, kind, title, provider_session_id)
        VALUES ('layout', ws, 'dedicated', 'Dashboard layout', 'fixture-layout');
    INSERT INTO conversation_message(id, thread_id, seq, role, author_id, text, state)
        VALUES ('fixture-q1', 'primary', 1, 'owner', 'owner', 'What is pending?', 'delivered'),
               ('fixture-q2', 'layout', 1, 'owner', 'owner', 'Keep the dashboard compact.', 'delivered');
    INSERT INTO conversation_message(thread_id, seq, role, text, state, reply_to, adapter)
        VALUES ('primary', 2, 'coordinator', 'Two layout choices need your review.', 'received', 'fixture-q1', 'fixture'),
               ('layout', 2, 'coordinator', 'We can narrow the sidebar and simplify the labels.', 'received', 'fixture-q2', 'fixture');
END $$;
