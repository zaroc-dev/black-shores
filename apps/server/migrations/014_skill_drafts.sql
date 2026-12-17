-- PC-10 (L3, part of S1): agent-drafted skills from distinct owner corrections, reviewed by the
-- owner against an exact draft digest, published as pinned immutable versions with a binding.
-- Drafts never appear in runtime selection.

CREATE TABLE skill_version (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    key text NOT NULL CHECK (key ~ '^[a-z0-9][a-z0-9-]{0,79}$'),
    revision integer NOT NULL CHECK (revision > 0),
    trigger text NOT NULL,
    instructions text NOT NULL,
    digest text NOT NULL,
    source_ref text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (workspace_id, key, revision)
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON skill_version
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- The active binding for a key. A project binding applies only inside that project.
CREATE TABLE skill_binding (
    workspace_id uuid NOT NULL REFERENCES workspace,
    key text NOT NULL,
    project_id uuid REFERENCES project,
    skill_version_id text NOT NULL REFERENCES skill_version,
    updated_by text NOT NULL REFERENCES actor,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (workspace_id, key)
);

CREATE TABLE skill_draft (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    key text NOT NULL CHECK (key ~ '^[a-z0-9][a-z0-9-]{0,79}$'),
    project_id uuid REFERENCES project,
    proposed_by text NOT NULL REFERENCES actor,
    base_skill_version_id text REFERENCES skill_version,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'dismissed')),
    published_skill_version_id text REFERENCES skill_version,
    reviewed_by text REFERENCES actor,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    reviewed_at timestamptz
);
-- One open draft per key.
CREATE UNIQUE INDEX skill_draft_pending_key ON skill_draft(workspace_id, key) WHERE state = 'pending';

CREATE TABLE skill_draft_version (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    draft_id text NOT NULL REFERENCES skill_draft,
    number integer NOT NULL CHECK (number > 0),
    trigger text NOT NULL CHECK (char_length(btrim(trigger)) BETWEEN 1 AND 200),
    instructions text NOT NULL CHECK (char_length(btrim(instructions)) BETWEEN 1 AND 20000),
    digest text NOT NULL,
    editor_id text NOT NULL REFERENCES actor,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (draft_id, number)
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON skill_draft_version
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- Canonical owner feedback supporting a draft. Each feedback counts once per draft; a
-- dismissed draft's evidence suppresses repeat drafts for the same key.
CREATE TABLE skill_draft_evidence (
    draft_id text NOT NULL REFERENCES skill_draft,
    canonical_feedback_ref text NOT NULL,
    source_issue_id text NOT NULL REFERENCES issue,
    PRIMARY KEY (draft_id, canonical_feedback_ref)
);

ALTER TABLE context_manifest ADD COLUMN skill_version_ids text[] NOT NULL DEFAULT '{}';
