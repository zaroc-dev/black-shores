-- Additive migration for PC-02C: immutable scope title snapshots and explicit issue dependencies.
-- Legacy scope_version rows created before migration 5 retain title = NULL without altering
-- immutable historical records or disabling the immutable_record trigger.

SET CONSTRAINTS ALL IMMEDIATE;

ALTER TABLE scope_version
    ADD COLUMN title text CHECK (title IS NULL OR char_length(btrim(title)) BETWEEN 1 AND 200);

SET CONSTRAINTS ALL DEFERRED;

CREATE OR REPLACE FUNCTION add_scope(target text, description text, criteria text) RETURNS void LANGUAGE sql AS $$
    INSERT INTO scope_version(id, issue_id, title, description, acceptance_criteria, author_id, digest)
    SELECT current_scope_id, id, title, $2, $3, 'owner',
           sha256(convert_to(jsonb_build_array(title, $2, $3)::text, 'UTF8'))
    FROM issue WHERE id = $1
$$;

CREATE TABLE issue_dependency (
    project_id uuid NOT NULL,
    issue_id text NOT NULL,
    requires_issue_id text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (issue_id, requires_issue_id),
    CHECK (issue_id <> requires_issue_id),
    FOREIGN KEY (project_id, issue_id) REFERENCES issue(project_id, id),
    FOREIGN KEY (project_id, requires_issue_id) REFERENCES issue(project_id, id)
);

CREATE INDEX issue_dependency_project_idx
    ON issue_dependency(project_id, issue_id, requires_issue_id);
CREATE INDEX issue_dependency_requires_idx
    ON issue_dependency(project_id, requires_issue_id);

CREATE OR REPLACE VIEW issue_json AS
SELECT i.id, p.key AS project_key, i.position, jsonb_build_object(
    'id', i.id, 'key', p.key || '-' || i.number, 'projectKey', p.key, 'number', i.number,
    'title', i.title, 'description', s.description, 'acceptanceCriteria', s.acceptance_criteria,
    'scopeId', i.current_scope_id, 'status', i.status, 'priority', i.priority, 'position', i.position,
    'parentId', i.parent_id, 'childIds', ARRAY(SELECT id FROM issue WHERE parent_id = i.id ORDER BY position, id),
    'dependencyIds', ARRAY(
        SELECT d.requires_issue_id
        FROM issue_dependency d
        WHERE d.issue_id = i.id
        ORDER BY d.requires_issue_id COLLATE "C"
    ),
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
