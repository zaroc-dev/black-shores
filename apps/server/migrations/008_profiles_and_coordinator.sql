-- PC-04: Coordinator generation bindings, service tokens, owner-authored profile
-- definitions, creation requests, and immutable versioned specialist identities.

ALTER TABLE actor DROP CONSTRAINT IF EXISTS actor_kind_check;
ALTER TABLE actor
    ADD CONSTRAINT actor_kind_check CHECK (kind IN ('human', 'coordinator', 'specialist', 'service')),
    ADD COLUMN avatar text NOT NULL DEFAULT '';

-- At most one active coordinator per installation (ADR-0011).
-- Explicit handover increments generation and fences prior coordinator tokens.
CREATE TABLE coordinator_binding (
    workspace_id uuid PRIMARY KEY REFERENCES workspace,
    actor_id text NOT NULL,
    generation integer NOT NULL DEFAULT 1 CHECK (generation > 0),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (workspace_id, actor_id) REFERENCES actor(workspace_id, id)
);

-- SHA-256 hashed bearer tokens for non-browser actors (coordinator, specialists, services).
-- When coordinator_generation is set, the token is valid only while coordinator_binding
-- still matches both actor_id and generation.
CREATE TABLE service_token (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    actor_id text NOT NULL,
    coordinator_generation integer CHECK (coordinator_generation IS NULL OR coordinator_generation > 0),
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    label text NOT NULL DEFAULT '' CHECK (char_length(label) <= 200),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz,
    revoked_at timestamptz,
    FOREIGN KEY (workspace_id, actor_id) REFERENCES actor(workspace_id, id)
);
CREATE INDEX service_token_actor ON service_token(actor_id) WHERE revoked_at IS NULL;

-- Owner-authored profile definitions. Authoring a definition never creates an agent
-- identity; only the active coordinator generation turns a definition into an identity.
CREATE TABLE profile_definition (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 200),
    origin text NOT NULL DEFAULT 'managed' CHECK (origin IN ('managed', 'declarative')),
    role text NOT NULL CHECK (char_length(btrim(role)) BETWEEN 1 AND 200),
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 20000),
    runtime text NOT NULL DEFAULT '' CHECK (char_length(runtime) <= 200),
    model text NOT NULL DEFAULT '' CHECK (char_length(model) <= 200),
    environment text NOT NULL DEFAULT '' CHECK (char_length(environment) <= 200),
    skill_refs jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(skill_refs) = 'array'),
    tool_requests jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(tool_requests) = 'array'),
    cost_constraints jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(cost_constraints) = 'object'),
    delegation_limits jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(delegation_limits) = 'object'),
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by text NOT NULL REFERENCES actor,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (workspace_id, id)
);
CREATE UNIQUE INDEX profile_definition_name ON profile_definition(workspace_id, lower(btrim(name)));

ALTER TABLE profile
    ADD COLUMN origin text NOT NULL DEFAULT 'managed' CHECK (origin IN ('declarative', 'managed', 'temporary')),
    ADD COLUMN definition_id text REFERENCES profile_definition,
    ADD COLUMN temporary_issue_id text REFERENCES issue,
    ADD COLUMN created_by_actor_id text REFERENCES actor,
    ADD COLUMN created_by_generation integer CHECK (created_by_generation IS NULL OR created_by_generation > 0),
    ADD COLUMN current_version_id text,
    ADD CONSTRAINT profile_temporary_issue CHECK (origin = 'temporary' OR temporary_issue_id IS NULL);

CREATE TABLE profile_version (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    profile_id text NOT NULL REFERENCES profile,
    number integer NOT NULL DEFAULT 1 CHECK (number > 0),
    role text NOT NULL CHECK (char_length(btrim(role)) BETWEEN 1 AND 200),
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 20000),
    runtime text NOT NULL DEFAULT '' CHECK (char_length(runtime) <= 200),
    model text NOT NULL DEFAULT '' CHECK (char_length(model) <= 200),
    environment text NOT NULL DEFAULT '' CHECK (char_length(environment) <= 200),
    skill_refs jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(skill_refs) = 'array'),
    tool_requests jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(tool_requests) = 'array'),
    cost_constraints jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(cost_constraints) = 'object'),
    delegation_limits jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(delegation_limits) = 'object'),
    author_id text NOT NULL REFERENCES actor,
    digest bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (profile_id, number),
    UNIQUE (profile_id, id)
);
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON profile_version
    FOR EACH ROW EXECUTE FUNCTION immutable_record();

WITH seeded AS (
    INSERT INTO profile_version(
        profile_id, number, role, instructions, runtime, model, environment,
        skill_refs, tool_requests, cost_constraints, delegation_limits, author_id, digest
    )
    SELECT
        p.id, p.version,
        'Fixture specialist',
        'Produces deterministic local HTML and Markdown fixture outputs.',
        'fixture', 'Deterministic fixture', 'Local fixture',
        '[]'::jsonb, '[]'::jsonb, '{}'::jsonb, '{}'::jsonb,
        'owner',
        sha256(convert_to(jsonb_build_object(
            'role', 'Fixture specialist',
            'instructions', 'Produces deterministic local HTML and Markdown fixture outputs.',
            'runtime', 'fixture',
            'model', 'Deterministic fixture',
            'environment', 'Local fixture',
            'skillRefs', '[]'::jsonb,
            'toolRequests', '[]'::jsonb,
            'costConstraints', '{}'::jsonb,
            'delegationLimits', '{}'::jsonb
        )::text, 'UTF8'))
    FROM profile p
    RETURNING id, profile_id
)
UPDATE profile p
SET current_version_id = s.id
FROM seeded s
WHERE p.id = s.profile_id;

ALTER TABLE profile
    ADD CONSTRAINT profile_current_version_fkey
    FOREIGN KEY (id, current_version_id)
    REFERENCES profile_version(profile_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE assignment
    DROP CONSTRAINT IF EXISTS assignment_profile_id_profile_version_fkey,
    ADD CONSTRAINT assignment_profile_id_fkey FOREIGN KEY (profile_id) REFERENCES profile(id),
    ADD COLUMN profile_version_id text REFERENCES profile_version,
    ADD COLUMN config_snapshot jsonb NOT NULL DEFAULT '{}'::jsonb;

UPDATE assignment a
SET profile_version_id = pv.id,
    config_snapshot = jsonb_build_object(
        'profileId', pv.profile_id,
        'profileVersion', pv.number,
        'profileVersionId', pv.id,
        'role', pv.role,
        'runtime', pv.runtime,
        'model', pv.model,
        'environment', pv.environment,
        'skillRefs', pv.skill_refs,
        'toolRequests', pv.tool_requests,
        'costConstraints', pv.cost_constraints,
        'delegationLimits', pv.delegation_limits,
        'digest', encode(pv.digest, 'hex')
    )
FROM profile_version pv
WHERE pv.profile_id = a.profile_id AND pv.number = a.profile_version;

CREATE TABLE agent_creation_request (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    definition_id text NOT NULL REFERENCES profile_definition,
    definition_version integer NOT NULL CHECK (definition_version > 0),
    requested_name text NOT NULL CHECK (char_length(btrim(requested_name)) BETWEEN 1 AND 200),
    temporary_issue_id text REFERENCES issue,
    requested_by text NOT NULL REFERENCES actor,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'fulfilled', 'cancelled', 'failed')),
    profile_id text REFERENCES profile,
    fulfilled_by text REFERENCES actor,
    fulfilled_generation integer CHECK (fulfilled_generation IS NULL OR fulfilled_generation > 0),
    error text,
    provider_run_id text,
    delivery_attempts integer NOT NULL DEFAULT 0,
    next_attempt_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    fulfilled_at timestamptz,
    UNIQUE (workspace_id, id)
);
CREATE INDEX agent_creation_request_pending ON agent_creation_request(next_attempt_at)
    WHERE state = 'pending';

ALTER TABLE planning_event DROP CONSTRAINT IF EXISTS planning_event_aggregate_kind_check;
ALTER TABLE planning_event
    ADD CONSTRAINT planning_event_aggregate_kind_check
    CHECK (aggregate_kind IN ('project', 'epic', 'profile_definition', 'profile', 'agent_request', 'coordinator'));
