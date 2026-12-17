-- PC-10 (L1, L2, L4): shared project experience versus private, automatically active
-- corrections, and the pinned guidance each context assembly used.

-- Short solution notes. Shared within the source project, never with other projects.
CREATE TABLE experience_note (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    project_id uuid NOT NULL REFERENCES project,
    issue_id text NOT NULL REFERENCES issue,
    author_actor_id text NOT NULL REFERENCES actor,
    outcome text NOT NULL CHECK (outcome IN ('attempted', 'verified')),
    summary text NOT NULL CHECK (char_length(btrim(summary)) BETWEEN 1 AND 2000),
    evidence_ref text NOT NULL DEFAULT '' CHECK (char_length(evidence_ref) <= 400),
    idempotency_key text NOT NULL CHECK (char_length(idempotency_key) BETWEEN 1 AND 200),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (author_actor_id, idempotency_key)
);
CREATE INDEX experience_note_project ON experience_note(project_id, created_at DESC);

-- Private to the specialist and the owner. Active on capture; one per canonical feedback,
-- including disabled and retired entries, so replayed feedback never reactivates them.
CREATE TABLE learning (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    specialist_actor_id text NOT NULL REFERENCES actor,
    project_id uuid REFERENCES project,
    canonical_feedback_ref text NOT NULL CHECK (char_length(canonical_feedback_ref) BETWEEN 1 AND 200),
    source_issue_id text NOT NULL REFERENCES issue,
    state text NOT NULL DEFAULT 'active' CHECK (state IN ('active', 'disabled', 'retired')),
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (specialist_actor_id, canonical_feedback_ref)
);

CREATE TABLE learning_version (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    learning_id text NOT NULL REFERENCES learning,
    number integer NOT NULL CHECK (number > 0),
    trigger text NOT NULL CHECK (char_length(btrim(trigger)) BETWEEN 1 AND 200),
    avoid text NOT NULL CHECK (char_length(avoid) <= 1000),
    preferred_action text NOT NULL CHECK (char_length(btrim(preferred_action)) BETWEEN 1 AND 1000),
    author_id text NOT NULL REFERENCES actor,
    digest text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (learning_id, number)
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON learning_version
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- Guidance selected for one assignment context: exact learning versions and budget use.
CREATE TABLE context_manifest (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    specialist_actor_id text NOT NULL REFERENCES actor,
    issue_id text NOT NULL REFERENCES issue,
    task_trigger text NOT NULL,
    learning_version_ids text[] NOT NULL,
    budget_chars integer NOT NULL CHECK (budget_chars > 0),
    used_chars integer NOT NULL CHECK (used_chars >= 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON context_manifest
    FOR EACH ROW EXECUTE FUNCTION immutable_record();
