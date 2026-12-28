-- PC-07: registered outbound workers, queued runs with pinned manifests, fenced leases
-- with an epoch, heartbeat-driven loss detection, structured run events and staged
-- outputs that are published once. Real adapters stay disabled until the PC-06
-- isolation trial selects a sandbox backend; the server enforces that gate at claim.

ALTER TABLE actor DROP CONSTRAINT IF EXISTS actor_kind_check;
ALTER TABLE actor ADD CONSTRAINT actor_kind_check
    CHECK (kind IN ('human', 'coordinator', 'specialist', 'service', 'worker'));

-- A worker advertises capabilities; it never carries provider credentials here.
CREATE TABLE worker (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    actor_id text NOT NULL UNIQUE,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 200),
    -- fake: the deterministic adapter over trusted synthetic fixtures. real: a provider
    -- adapter, which cannot claim work until the isolation gate opens.
    adapter_origin text NOT NULL CHECK (adapter_origin IN ('fake', 'real')),
    runtimes text[] NOT NULL CHECK (cardinality(runtimes) BETWEEN 1 AND 20),
    environments text[] NOT NULL CHECK (cardinality(environments) BETWEEN 1 AND 20),
    capacity integer NOT NULL CHECK (capacity BETWEEN 1 AND 64),
    host_kind text NOT NULL CHECK (host_kind IN ('always_on', 'desktop')),
    inference text NOT NULL CHECK (inference IN ('local', 'cloud')),
    billing text NOT NULL CHECK (billing IN ('none', 'subscription', 'api')),
    last_seen_at timestamptz,
    registered_by text NOT NULL REFERENCES actor,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (workspace_id, actor_id) REFERENCES actor(workspace_id, id),
    -- The fake adapter serves only the fake runtime, and a real adapter never claims it.
    CHECK (CASE WHEN adapter_origin = 'fake' THEN runtimes <@ ARRAY['fake']
                ELSE NOT ('fake' = ANY(runtimes)) END)
);
CREATE UNIQUE INDEX worker_name ON worker(workspace_id, lower(btrim(name)));

ALTER TABLE run DROP CONSTRAINT IF EXISTS run_state_check;
ALTER TABLE run ADD CONSTRAINT run_state_check
    CHECK (state IN ('queued', 'running', 'succeeded', 'failed', 'stopped', 'lost', 'cancelled'));
ALTER TABLE run
    ADD COLUMN queued_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ADD COLUMN worker_id text REFERENCES worker,
    ADD COLUMN lease_epoch integer NOT NULL DEFAULT 0 CHECK (lease_epoch >= 0),
    ADD COLUMN lease_expires_at timestamptz,
    ADD COLUMN heartbeat_at timestamptz,
    ADD COLUMN progress_message text CHECK (char_length(progress_message) <= 500),
    ADD COLUMN manifest jsonb,
    ADD COLUMN manifest_digest text,
    -- fixture: the in-process demo path. fake/real: the leasing worker's adapter.
    ADD COLUMN adapter_origin text DEFAULT 'fixture'
        CHECK (adapter_origin IN ('fixture', 'fake', 'real')),
    ADD COLUMN previous_run_id text REFERENCES run,
    ADD COLUMN end_reason text CHECK (char_length(end_reason) <= 200),
    ADD COLUMN reconciled_at timestamptz,
    ADD CONSTRAINT run_manifest_digest CHECK ((manifest IS NULL) = (manifest_digest IS NULL));
-- Earlier runs were ordered by start; keep that order instead of the migration time.
UPDATE run SET queued_at = started_at;

DROP INDEX one_live_run;
CREATE UNIQUE INDEX one_live_run ON run(issue_id) WHERE state IN ('queued', 'running');
CREATE INDEX run_queue ON run(queued_at, id) WHERE state = 'queued';
CREATE INDEX run_leases ON run(lease_expires_at) WHERE state = 'running' AND worker_id IS NOT NULL;

-- The configuration a run executes is fixed once queued, so a retry reproduces it.
CREATE FUNCTION run_manifest_pinned() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.manifest IS DISTINCT FROM OLD.manifest
       OR NEW.manifest_digest IS DISTINCT FROM OLD.manifest_digest THEN
        RAISE EXCEPTION 'run manifest is pinned';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER manifest_pinned BEFORE UPDATE ON run
    FOR EACH ROW EXECUTE FUNCTION run_manifest_pinned();

-- Structured worker events. Messages are untrusted text and never instructions.
CREATE TABLE run_event (
    run_id text NOT NULL REFERENCES run,
    seq integer NOT NULL CHECK (seq > 0),
    epoch integer NOT NULL CHECK (epoch > 0),
    kind text NOT NULL CHECK (kind IN ('progress', 'tool', 'log', 'usage')),
    message text NOT NULL CHECK (char_length(message) <= 2000),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (run_id, seq)
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON run_event
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- Outputs uploaded under a lease. They survive lease loss and are published at most once.
CREATE TABLE run_output (
    run_id text NOT NULL REFERENCES run,
    name text NOT NULL CHECK (name IN ('index.html', 'report.md')),
    blob_id text NOT NULL REFERENCES blob,
    epoch integer NOT NULL CHECK (epoch > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (run_id, name)
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON run_output
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

CREATE UNIQUE INDEX revision_once_per_run ON revision(run_id, artifact_id);
