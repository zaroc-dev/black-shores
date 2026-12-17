-- Coordinator approval prompts and tool activity inside conversations (H5).
-- A provider run may pause on an approval prompt. The owner answers it in the thread, or
-- an autonomous thread answers it automatically; the dispatcher relays the decision to the
-- exact run, prompt and execution generation that asked. Tool calls are kept as untrusted
-- provider text for display only.

ALTER TABLE conversation_thread
    ADD COLUMN auto_approve boolean NOT NULL DEFAULT false;

-- The last provider event sequence read for a run, so a reconnect replays only newer events.
ALTER TABLE conversation_message
    ADD COLUMN activity_seq bigint NOT NULL DEFAULT -1;

CREATE TABLE conversation_approval (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    -- The owner message whose provider run asked.
    message_id text NOT NULL REFERENCES conversation_message,
    provider_run_id text NOT NULL,
    provider_prompt_id text NOT NULL,
    provider_generation bigint,
    command text NOT NULL CHECK (char_length(command) <= 4000),
    description text NOT NULL CHECK (char_length(description) <= 4000),
    choices text[] NOT NULL CHECK (choices <@ ARRAY['once', 'session', 'deny']
                                   AND cardinality(choices) > 0),
    -- pending -> answering (decided, not yet relayed) -> answered | expired | failed.
    -- expired: the provider stopped waiting (timeout, run ended, answered elsewhere).
    state text NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'answering', 'answered', 'expired', 'failed')),
    choice text CHECK (choice IN ('once', 'session', 'deny')),
    decided_by text CHECK (decided_by IN ('owner', 'auto')),
    decided_at timestamptz,
    error text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (provider_run_id, provider_prompt_id),
    CHECK ((choice IS NULL) = (decided_by IS NULL)),
    CHECK ((choice IS NULL) = (decided_at IS NULL)),
    CHECK (state NOT IN ('answering', 'answered') OR choice IS NOT NULL),
    CHECK (choice IS NULL OR choice = ANY (choices))
);
CREATE INDEX conversation_approval_message ON conversation_approval(message_id);

CREATE TABLE conversation_tool_call (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    message_id text NOT NULL REFERENCES conversation_message,
    provider_run_id text NOT NULL,
    started_seq bigint NOT NULL,
    call_id text,
    tool text NOT NULL CHECK (char_length(tool) BETWEEN 1 AND 200),
    input_preview text NOT NULL DEFAULT '' CHECK (char_length(input_preview) <= 2000),
    output_preview text CHECK (char_length(output_preview) <= 2000),
    state text NOT NULL DEFAULT 'running' CHECK (state IN ('running', 'ok', 'error')),
    duration_ms bigint,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (provider_run_id, started_seq)
);
CREATE INDEX conversation_tool_call_message ON conversation_tool_call(message_id);

-- Development fixtures: one finished tool call on the sample transcript.
DO $$
BEGIN
    IF coalesce(current_setting('bs.keep_fixtures', true), '') <> 'on' THEN
        RETURN;
    END IF;
    INSERT INTO conversation_tool_call(message_id, provider_run_id, started_seq, call_id, tool,
                                       input_preview, output_preview, state, duration_ms)
        VALUES ('fixture-q1', 'fixture-run', 0, 'fixture-call', 'search_files',
                'pending decisions', '2 matches', 'ok', 840);
END $$;
