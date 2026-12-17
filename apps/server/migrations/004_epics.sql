CREATE TABLE epic (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    project_id uuid NOT NULL REFERENCES project,
    title text NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 200),
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 20000),
    position numeric NOT NULL,
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, id)
);

CREATE INDEX epic_order ON epic(project_id, position, id);

SET CONSTRAINTS ALL IMMEDIATE;

ALTER TABLE issue
    ADD COLUMN epic_id text,
    ADD CONSTRAINT issue_epic_root_only CHECK (parent_id IS NULL OR epic_id IS NULL),
    ADD CONSTRAINT issue_project_epic_fkey
        FOREIGN KEY (project_id, epic_id) REFERENCES epic(project_id, id);

SET CONSTRAINTS ALL DEFERRED;

CREATE INDEX issue_epic_idx ON issue(project_id, epic_id) WHERE epic_id IS NOT NULL;

CREATE OR REPLACE VIEW epic_json AS
SELECT e.id, p.key AS project_key, e.position, jsonb_build_object(
    'id', e.id,
    'projectKey', p.key,
    'title', e.title,
    'description', e.description,
    'position', e.position,
    'version', e.version
) AS doc
FROM epic e
JOIN project_json p ON p.id = e.project_id;

CREATE OR REPLACE VIEW issue_json AS
SELECT i.id, p.key AS project_key, i.position, jsonb_build_object(
    'id', i.id, 'key', p.key || '-' || i.number, 'projectKey', p.key, 'number', i.number,
    'title', i.title, 'description', s.description, 'acceptanceCriteria', s.acceptance_criteria,
    'scopeId', i.current_scope_id, 'status', i.status, 'priority', i.priority, 'position', i.position,
    'parentId', i.parent_id, 'childIds', ARRAY(SELECT id FROM issue WHERE parent_id = i.id ORDER BY position, id),
    'epicId', e.id,
    'epic', CASE WHEN e.id IS NOT NULL THEN jsonb_build_object('id', e.id, 'title', e.title) END,
    'assignee', CASE WHEN a.id IS NOT NULL THEN jsonb_build_object('id', f.id, 'name', a.name) END,
    'blockedReason', i.blocked_reason, 'activeRun', EXISTS(SELECT FROM run WHERE issue_id = i.id AND state = 'running'),
    'version', i.version
) AS doc
FROM issue i
JOIN project_json p ON p.id = i.project_id
JOIN scope_version s ON s.id = i.current_scope_id
LEFT JOIN issue root ON root.id = i.parent_id AND root.project_id = i.project_id
LEFT JOIN epic e ON e.id = coalesce(i.epic_id, root.epic_id) AND e.project_id = i.project_id
LEFT JOIN profile f ON f.id = i.assignee_profile_id
LEFT JOIN actor a ON a.id = f.specialist_actor_id;
