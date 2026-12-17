-- PC-05: Per-project authority matrix & policy versions, unified durable event history
-- with replay cursors, persistent exact-target Inbox decisions, lead delegation rosters,
-- direct peer messaging with issue-access revocation, and authenticated MCP bridge.

-- 1. Unified monotonic durable event stream (committed transaction order; excludes private Home chat).
CREATE TABLE workspace_event (
    seq bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    id text NOT NULL UNIQUE DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    project_id uuid REFERENCES project,
    issue_id text REFERENCES issue,
    aggregate_kind text NOT NULL,
    aggregate_id text NOT NULL,
    aggregate_version integer NOT NULL DEFAULT 1 CHECK (aggregate_version >= 0),
    actor_id text NOT NULL REFERENCES actor,
    kind text NOT NULL,
    payload jsonb NOT NULL DEFAULT '{}'::jsonb,
    correlation_id text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX workspace_event_ws_seq ON workspace_event(workspace_id, seq);
CREATE INDEX workspace_event_project_seq ON workspace_event(project_id, seq) WHERE project_id IS NOT NULL;
CREATE INDEX workspace_event_issue_seq ON workspace_event(issue_id, seq) WHERE issue_id IS NOT NULL;
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON workspace_event
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- Backfill existing domain_event and planning_event rows in chronological order.
INSERT INTO workspace_event(
    workspace_id, project_id, issue_id, aggregate_kind, aggregate_id,
    aggregate_version, actor_id, kind, payload, correlation_id, created_at
)
SELECT
    de.workspace_id,
    i.project_id,
    de.issue_id,
    'issue',
    de.issue_id,
    de.version,
    de.actor_id,
    de.kind,
    de.payload,
    de.correlation_id,
    de.created_at
FROM domain_event de
JOIN issue i ON i.id = de.issue_id
ORDER BY de.created_at, de.event_id;

INSERT INTO workspace_event(
    workspace_id, project_id, issue_id, aggregate_kind, aggregate_id,
    aggregate_version, actor_id, kind, payload, correlation_id, created_at
)
SELECT
    pe.workspace_id,
    CASE WHEN pe.aggregate_kind = 'project' THEN pe.aggregate_id::uuid ELSE NULL END,
    NULL,
    pe.aggregate_kind,
    pe.aggregate_id,
    pe.version,
    pe.actor_id,
    pe.kind,
    pe.payload,
    pe.correlation_id,
    pe.created_at
FROM planning_event pe
ORDER BY pe.created_at, pe.event_id;

-- Mirror every future committed domain_event and planning_event into workspace_event.
CREATE OR REPLACE FUNCTION mirror_domain_event_to_workspace() RETURNS trigger AS $$
DECLARE
    proj_id uuid;
BEGIN
    SELECT project_id INTO proj_id FROM issue WHERE id = NEW.issue_id;
    INSERT INTO workspace_event(
        workspace_id, project_id, issue_id, aggregate_kind, aggregate_id,
        aggregate_version, actor_id, kind, payload, correlation_id, created_at
    ) VALUES (
        NEW.workspace_id, proj_id, NEW.issue_id, 'issue', NEW.issue_id,
        NEW.version, NEW.actor_id, NEW.kind, NEW.payload, NEW.correlation_id, NEW.created_at
    );
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER domain_event_to_workspace_event
    AFTER INSERT ON domain_event
    FOR EACH ROW EXECUTE FUNCTION mirror_domain_event_to_workspace();

CREATE OR REPLACE FUNCTION mirror_planning_event_to_workspace() RETURNS trigger AS $$
DECLARE
    proj_id uuid := NULL;
BEGIN
    IF NEW.aggregate_kind = 'project' THEN
        proj_id := NEW.aggregate_id::uuid;
    ELSIF NEW.aggregate_kind = 'epic' THEN
        SELECT project_id INTO proj_id FROM epic WHERE id = NEW.aggregate_id;
    END IF;
    INSERT INTO workspace_event(
        workspace_id, project_id, issue_id, aggregate_kind, aggregate_id,
        aggregate_version, actor_id, kind, payload, correlation_id, created_at
    ) VALUES (
        NEW.workspace_id, proj_id, NULL, NEW.aggregate_kind, NEW.aggregate_id,
        NEW.version, NEW.actor_id, NEW.kind, NEW.payload, NEW.correlation_id, NEW.created_at
    );
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER planning_event_to_workspace_event
    AFTER INSERT ON planning_event
    FOR EACH ROW EXECUTE FUNCTION mirror_planning_event_to_workspace();

-- 2. Consumer replay cursors.
CREATE TABLE event_cursor (
    workspace_id uuid NOT NULL REFERENCES workspace,
    consumer_id text NOT NULL CHECK (char_length(btrim(consumer_id)) BETWEEN 1 AND 200),
    last_seq bigint NOT NULL DEFAULT 0 CHECK (last_seq >= 0),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (workspace_id, consumer_id)
);

-- 3. Persistent Inbox decisions pinned to actor, action, scope, target digest, policy version and expiry.
CREATE TABLE decision_request (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    project_id uuid NOT NULL REFERENCES project,
    issue_id text REFERENCES issue,
    scope_id text,
    action text NOT NULL CHECK (char_length(btrim(action)) BETWEEN 1 AND 100),
    requested_by text NOT NULL REFERENCES actor,
    target_digest text NOT NULL CHECK (char_length(btrim(target_digest)) BETWEEN 1 AND 200),
    target_summary text NOT NULL DEFAULT '' CHECK (char_length(target_summary) <= 2000),
    consequence text NOT NULL DEFAULT '' CHECK (char_length(consequence) <= 2000),
    thread_id text NOT NULL DEFAULT '' CHECK (char_length(thread_id) <= 200),
    iteration integer NOT NULL DEFAULT 1 CHECK (iteration > 0),
    policy_version_id text NOT NULL REFERENCES project_policy_version,
    policy_version integer NOT NULL CHECK (policy_version > 0),
    status text NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'approved', 'declined', 'revoked', 'expired')),
    resolved_by text REFERENCES actor,
    resolved_surface text CHECK (resolved_surface IS NULL OR resolved_surface IN ('web', 'discord', 'mcp', 'api')),
    resolution_note text NOT NULL DEFAULT '' CHECK (char_length(resolution_note) <= 2000),
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    expires_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    resolved_at timestamptz,
    revoked_at timestamptz,
    FOREIGN KEY (issue_id, scope_id) REFERENCES scope_version(issue_id, id)
);
CREATE INDEX decision_request_ws_status ON decision_request(workspace_id, status, created_at DESC);
CREATE INDEX decision_request_issue ON decision_request(issue_id, created_at DESC) WHERE issue_id IS NOT NULL;

-- 4. Immutable authority evaluation audit log.
CREATE TABLE authority_evaluation_log (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspace,
    project_id uuid NOT NULL REFERENCES project,
    issue_id text REFERENCES issue,
    actor_id text NOT NULL REFERENCES actor,
    action text NOT NULL,
    outcome text NOT NULL CHECK (outcome IN ('allowed', 'pending', 'denied')),
    reason text NOT NULL,
    policy_version_id text NOT NULL REFERENCES project_policy_version,
    policy_version integer NOT NULL CHECK (policy_version > 0),
    target_digest text NOT NULL DEFAULT '',
    decision_id text REFERENCES decision_request,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON authority_evaluation_log
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- 5. Action execution audit records.
CREATE TABLE action_execution (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    project_id uuid NOT NULL REFERENCES project,
    issue_id text REFERENCES issue,
    scope_id text,
    actor_id text NOT NULL REFERENCES actor,
    action text NOT NULL,
    target_digest text NOT NULL,
    policy_version_id text NOT NULL REFERENCES project_policy_version,
    policy_version integer NOT NULL CHECK (policy_version > 0),
    decision_id text REFERENCES decision_request,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON action_execution
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

-- 6. Lead delegation rosters and child assignment delegation state (E5).
ALTER TABLE assignment
    ADD COLUMN parent_assignment_id text REFERENCES assignment,
    ADD COLUMN delegation_state text NOT NULL DEFAULT 'active'
        CHECK (delegation_state IN ('active', 'pending_handoff', 'dispatched', 'cancelled')),
    ADD COLUMN roster_version integer NOT NULL DEFAULT 1 CHECK (roster_version > 0);

CREATE TABLE lead_roster_member (
    assignment_id text NOT NULL REFERENCES assignment,
    profile_id text NOT NULL REFERENCES profile,
    added_by text NOT NULL REFERENCES actor,
    removed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (assignment_id, profile_id)
);
CREATE INDEX lead_roster_active ON lead_roster_member(assignment_id) WHERE removed_at IS NULL;

-- 7. Direct peer messaging and explicit issue access revocation (E6).
CREATE TABLE issue_access_revocation (
    issue_id text NOT NULL REFERENCES issue,
    actor_id text NOT NULL REFERENCES actor,
    revoked_by text NOT NULL REFERENCES actor,
    revoked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (issue_id, actor_id)
);

CREATE TABLE agent_message (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    issue_id text NOT NULL REFERENCES issue,
    sender_actor_id text NOT NULL REFERENCES actor,
    recipient_actor_id text NOT NULL REFERENCES actor,
    reply_to_id text REFERENCES agent_message,
    body text NOT NULL CHECK (char_length(btrim(body)) BETWEEN 1 AND 20000),
    artifact_ref text CHECK (artifact_ref IS NULL OR char_length(artifact_ref) <= 200),
    idempotency_key text NOT NULL CHECK (char_length(btrim(idempotency_key)) BETWEEN 1 AND 200),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (workspace_id, sender_actor_id, idempotency_key)
);
CREATE INDEX agent_message_issue ON agent_message(issue_id, created_at ASC, id ASC);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON agent_message
    FOR EACH ROW EXECUTE FUNCTION immutable_record();
