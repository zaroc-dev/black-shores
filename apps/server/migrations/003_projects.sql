ALTER TABLE project
    ADD COLUMN description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 20000),
    ADD COLUMN archived_at timestamptz,
    ADD COLUMN current_policy_id text NOT NULL DEFAULT gen_random_uuid()::text,
    ADD CONSTRAINT project_name_length CHECK (char_length(btrim(name)) BETWEEN 1 AND 200);

CREATE TABLE project_policy_version (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    project_id uuid NOT NULL REFERENCES project,
    number integer NOT NULL DEFAULT 1 CHECK (number > 0),
    rules jsonb NOT NULL CHECK (jsonb_typeof(rules) = 'object'),
    author_id text NOT NULL REFERENCES actor,
    digest bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, number),
    UNIQUE (project_id, id)
);

CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON project_policy_version
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

INSERT INTO project_policy_version(id, project_id, number, rules, author_id, digest)
SELECT p.current_policy_id, p.id, 1, r.rules, 'owner', sha256(convert_to(r.rules::text, 'UTF8'))
FROM project p
CROSS JOIN (
    SELECT jsonb_build_object(
        'propose_issue', 'allow',
        'start_self_proposed', 'ask',
        'run_authorized', 'allow',
        'create_agent', 'deny',
        'change_lead_roster', 'deny',
        'message_specialist', 'deny',
        'new_provider', 'ask',
        'wake_host', 'ask',
        'api_spend', 'ask',
        'push', 'ask',
        'create_pr', 'ask',
        'merge', 'ask',
        'publish', 'ask',
        'deploy', 'ask',
        'vault_write', 'deny'
    ) AS rules
) r;

ALTER TABLE project
    ADD CONSTRAINT project_current_policy_fkey
    FOREIGN KEY (id, current_policy_id)
    REFERENCES project_policy_version(project_id, id) DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE planning_event (
    event_id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspace,
    aggregate_kind text NOT NULL CHECK (aggregate_kind IN ('project', 'epic')),
    aggregate_id text NOT NULL,
    version integer NOT NULL CHECK (version > 0),
    actor_id text NOT NULL REFERENCES actor,
    kind text NOT NULL,
    payload jsonb NOT NULL,
    correlation_id text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (aggregate_kind, aggregate_id, version)
);

CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON planning_event
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

CREATE OR REPLACE VIEW project_json AS
SELECT p.id, p.key, jsonb_build_object(
    'id', p.id,
    'key', p.key,
    'name', p.name,
    'description', p.description,
    'archivedAt', p.archived_at,
    'version', p.version,
    'policy', jsonb_build_object(
        'id', pv.id,
        'version', pv.number,
        'rules', pv.rules
    )
) AS doc, p.archived_at
FROM project p
JOIN local_workspace w ON p.workspace_id = w.id
JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id;
