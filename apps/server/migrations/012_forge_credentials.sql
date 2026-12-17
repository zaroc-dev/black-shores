-- PC-11: Forge accounts, redacted credential bindings, per-project forge settings,
-- and immutable trusted broker audit log (ADR-0018, F1, F2, B3, T1).
-- Secret material is never stored in PostgreSQL; only non-secret references are stored.

CREATE TABLE forge_account (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    provider text NOT NULL CHECK (provider IN ('github', 'gitlab')),
    host text NOT NULL CHECK (char_length(btrim(host)) BETWEEN 1 AND 255),
    account_kind text NOT NULL CHECK (account_kind IN ('dedicated_automation', 'existing_personal')),
    expected_account_id text NOT NULL CHECK (char_length(btrim(expected_account_id)) BETWEEN 1 AND 200),
    account_login text NOT NULL CHECK (char_length(btrim(account_login)) BETWEEN 1 AND 200),
    git_author_name text NOT NULL CHECK (char_length(btrim(git_author_name)) BETWEEN 1 AND 200),
    git_author_email text NOT NULL CHECK (char_length(btrim(git_author_email)) BETWEEN 1 AND 254),
    git_committer_name text NOT NULL CHECK (char_length(btrim(git_committer_name)) BETWEEN 1 AND 200),
    git_committer_email text NOT NULL CHECK (char_length(btrim(git_committer_email)) BETWEEN 1 AND 254),
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by text NOT NULL REFERENCES actor,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (workspace_id, provider, host, expected_account_id)
);
CREATE INDEX forge_account_ws ON forge_account(workspace_id, created_at ASC, id ASC);

CREATE TABLE credential_binding (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    account_id text NOT NULL REFERENCES forge_account,
    label text NOT NULL CHECK (char_length(btrim(label)) BETWEEN 1 AND 200),
    provider text NOT NULL CHECK (provider IN ('github', 'gitlab')),
    binding_role text NOT NULL CHECK (binding_role IN ('forge_cli', 'git_https', 'git_ssh')),
    integration_mode text NOT NULL
        CHECK (integration_mode IN ('gh_cli', 'github_app', 'glab_cli', 'gitlab_token', 'git_https', 'git_ssh')),
    allowed_host text NOT NULL CHECK (char_length(btrim(allowed_host)) BETWEEN 1 AND 255),
    expected_account_id text NOT NULL CHECK (char_length(btrim(expected_account_id)) BETWEEN 1 AND 200),
    secret_ref_kind text NOT NULL
        CHECK (secret_ref_kind IN ('agenix_file', 'sops_file', 'broker_cli_profile', 'env_ref', 'fake_test_ref')),
    secret_ref text NOT NULL CHECK (char_length(btrim(secret_ref)) BETWEEN 1 AND 500),
    webhook_secret_ref text CHECK (webhook_secret_ref IS NULL OR char_length(btrim(webhook_secret_ref)) BETWEEN 1 AND 500),
    permitted_repositories jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(permitted_repositories) = 'array'),
    capabilities jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(capabilities) = 'array'),
    status text NOT NULL DEFAULT 'unverified'
        CHECK (status IN ('unverified', 'verified', 'mismatch', 'expired', 'revoked')),
    setup_blocked_reason text NOT NULL DEFAULT 'awaiting_verification'
        CHECK (char_length(setup_blocked_reason) <= 200),
    verified_account_id text,
    verified_account_login text,
    verified_at timestamptz,
    rotated_at timestamptz,
    rotation_count integer NOT NULL DEFAULT 0 CHECK (rotation_count >= 0),
    last_used_at timestamptz,
    last_error text NOT NULL DEFAULT '' CHECK (char_length(last_error) <= 2000),
    expires_at timestamptz,
    revoked_at timestamptz,
    revoked_by text REFERENCES actor,
    revoked_reason text NOT NULL DEFAULT '' CHECK (char_length(revoked_reason) <= 1000),
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by text NOT NULL REFERENCES actor,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX credential_binding_ws ON credential_binding(workspace_id, created_at ASC, id ASC);
CREATE INDEX credential_binding_account ON credential_binding(account_id);

CREATE TABLE project_forge_settings (
    project_id uuid PRIMARY KEY REFERENCES project,
    workspace_id uuid NOT NULL REFERENCES workspace,
    account_id text REFERENCES forge_account,
    forge_binding_id text REFERENCES credential_binding,
    git_binding_id text REFERENCES credential_binding,
    repository_path text NOT NULL DEFAULT '' CHECK (char_length(repository_path) <= 300),
    setup_mode text NOT NULL DEFAULT 'gh_cli'
        CHECK (setup_mode IN ('gh_cli', 'github_app', 'glab_cli', 'gitlab_token')),
    assignment_intake_enabled boolean NOT NULL DEFAULT false,
    mention_intake_enabled boolean NOT NULL DEFAULT false,
    webhook_secret_ref text CHECK (webhook_secret_ref IS NULL OR char_length(btrim(webhook_secret_ref)) BETWEEN 1 AND 500),
    callback_verified boolean NOT NULL DEFAULT false,
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by text NOT NULL REFERENCES actor,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE broker_audit_log (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    project_id uuid REFERENCES project,
    issue_id text REFERENCES issue,
    actor_id text NOT NULL REFERENCES actor,
    credential_binding_id text REFERENCES credential_binding,
    binding_version integer,
    action text NOT NULL CHECK (char_length(btrim(action)) BETWEEN 1 AND 100),
    target_host text NOT NULL CHECK (char_length(btrim(target_host)) BETWEEN 1 AND 255),
    target_repo text NOT NULL DEFAULT '' CHECK (char_length(target_repo) <= 300),
    target_digest text NOT NULL DEFAULT '' CHECK (char_length(target_digest) <= 200),
    outcome text NOT NULL CHECK (outcome IN ('succeeded', 'blocked', 'uncertain', 'reconciled')),
    reason text NOT NULL DEFAULT '' CHECK (char_length(reason) <= 500),
    effective_account_id text,
    sanitized_receipt jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(sanitized_receipt) = 'object'),
    idempotency_key text NOT NULL CHECK (char_length(btrim(idempotency_key)) BETWEEN 1 AND 200),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX broker_audit_ws ON broker_audit_log(workspace_id, created_at DESC, id DESC);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON broker_audit_log
    FOR EACH ROW EXECUTE FUNCTION immutable_record();
