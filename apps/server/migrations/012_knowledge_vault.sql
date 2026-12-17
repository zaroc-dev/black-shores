-- PC-10 (K1–K4): the Markdown vault lives on disk and stays authoritative. The database keeps
-- the index of observed digests, immutable revision snapshots (history, attribution, rollback),
-- preserved conflicting submissions, owner path rules, review proposals and clarifications.

-- One row per normalized relative path ever observed or written inside the vault directory.
CREATE TABLE vault_file (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    path text NOT NULL CHECK (char_length(path) BETWEEN 1 AND 400),
    current_digest text NOT NULL,
    revision_count integer NOT NULL DEFAULT 0 CHECK (revision_count >= 0),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (workspace_id, path)
);

-- Snapshots of each observed content. External edits are recorded with an unknown author.
CREATE TABLE vault_revision (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    file_id text NOT NULL REFERENCES vault_file,
    number integer NOT NULL CHECK (number > 0),
    digest text NOT NULL,
    content bytea NOT NULL,
    actor_id text REFERENCES actor,
    origin text NOT NULL CHECK (origin IN ('owner', 'agent', 'external', 'restore', 'review')),
    source_ref text NOT NULL DEFAULT '' CHECK (char_length(source_ref) <= 400),
    restored_from_id text REFERENCES vault_revision,
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (file_id, number),
    CHECK ((origin = 'external') = (actor_id IS NULL))
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON vault_revision
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- A save based on a digest that no longer matches the file. The rejected text is kept so both
-- contributions remain available for resolution.
CREATE TABLE vault_conflict (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    file_id text NOT NULL REFERENCES vault_file,
    actor_id text NOT NULL REFERENCES actor,
    base_digest text,
    current_digest text NOT NULL,
    proposed bytea NOT NULL,
    source_ref text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    resolved_at timestamptz
);

-- Owner rules for agent writes below a path prefix. The most specific prefix applies.
CREATE TABLE vault_path_policy (
    workspace_id uuid NOT NULL REFERENCES workspace,
    path_prefix text NOT NULL CHECK (char_length(path_prefix) BETWEEN 1 AND 400),
    mode text NOT NULL CHECK (mode IN ('read_only', 'review', 'write')),
    updated_by text NOT NULL REFERENCES actor,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (workspace_id, path_prefix)
);

-- An agent edit to a review-required path waits for the owner. Approval applies only to this
-- exact proposal digest and only while the file still has the base digest.
CREATE TABLE vault_proposal (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    path text NOT NULL,
    project_id uuid REFERENCES project,
    issue_id text REFERENCES issue,
    actor_id text NOT NULL REFERENCES actor,
    base_digest text,
    content bytea NOT NULL,
    digest text NOT NULL,
    source_ref text NOT NULL DEFAULT '',
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'rejected', 'stale')),
    revision_id text REFERENCES vault_revision,
    decided_by text REFERENCES actor,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    decided_at timestamptz,
    UNIQUE (workspace_id, actor_id, path, digest)
);

-- K3 inbox fallback: one question per issue and key, reused on retry.
CREATE TABLE clarification (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    issue_id text NOT NULL REFERENCES issue,
    question_key text NOT NULL CHECK (char_length(btrim(question_key)) BETWEEN 1 AND 200),
    question text NOT NULL CHECK (char_length(btrim(question)) BETWEEN 1 AND 4000),
    checked_refs jsonb NOT NULL DEFAULT '[]'::jsonb,
    asked_by text NOT NULL REFERENCES actor,
    state text NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'answered')),
    answer text,
    answered_by text REFERENCES actor,
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    answered_at timestamptz,
    UNIQUE (issue_id, question_key),
    CHECK ((state = 'answered') = (answer IS NOT NULL AND answered_by IS NOT NULL))
);
