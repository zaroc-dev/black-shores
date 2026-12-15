-- The development identity is bound to this installation, never a request parameter.
CREATE TABLE actor (
    id text PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspace,
    kind text NOT NULL CHECK (kind IN ('human','specialist')),
    name text NOT NULL,
    disabled_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id,id)
);
ALTER TABLE workspace ADD COLUMN owner_actor_id text,
    ADD FOREIGN KEY (id,owner_actor_id) REFERENCES actor(workspace_id,id);
ALTER TABLE project ADD COLUMN version integer NOT NULL DEFAULT 1,
    ADD COLUMN next_issue_number integer NOT NULL DEFAULT 1;

CREATE TABLE profile (
    id text PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspace,
    specialist_actor_id text UNIQUE NOT NULL,
    version integer NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (workspace_id,specialist_actor_id) REFERENCES actor(workspace_id,id),
    UNIQUE (id,version)
);
CREATE TABLE issue (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    project_id uuid NOT NULL REFERENCES project,
    number integer NOT NULL CHECK (number > 0),
    parent_id text,
    title text NOT NULL CHECK (btrim(title) <> ''),
    status text NOT NULL DEFAULT 'backlog' CHECK (status IN
        ('backlog','todo','in_progress','blocked','in_review','done','cancelled')),
    priority text NOT NULL DEFAULT 'none' CHECK (priority IN ('none','low','medium','high','urgent')),
    position numeric NOT NULL,
    assignee_profile_id text REFERENCES profile,
    current_scope_id text NOT NULL DEFAULT gen_random_uuid()::text,
    blocked_reason text,
    version integer NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id,number),
    UNIQUE (project_id,id),
    CHECK (parent_id <> id),
    FOREIGN KEY (project_id,parent_id) REFERENCES issue(project_id,id)
);
CREATE INDEX board_order ON issue(project_id,status,position);
CREATE INDEX child_order ON issue(project_id,parent_id,position);
CREATE TABLE scope_version (
    id text PRIMARY KEY,
    issue_id text NOT NULL REFERENCES issue,
    number integer NOT NULL DEFAULT 1,
    description text NOT NULL,
    acceptance_criteria text NOT NULL,
    author_id text NOT NULL REFERENCES actor,
    digest bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (issue_id,number), UNIQUE (issue_id,id)
);
ALTER TABLE issue ADD FOREIGN KEY (id,current_scope_id)
    REFERENCES scope_version(issue_id,id) DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE assignment (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    issue_id text NOT NULL REFERENCES issue,
    scope_id text NOT NULL,
    profile_id text NOT NULL,
    profile_version integer NOT NULL,
    requested_by text NOT NULL REFERENCES actor,
    base_revision_id text,
    instructions text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (profile_id,profile_version) REFERENCES profile(id,version),
    FOREIGN KEY (issue_id,scope_id) REFERENCES scope_version(issue_id,id),
    UNIQUE (issue_id,id)
);
CREATE TABLE run (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    issue_id text NOT NULL,
    assignment_id text NOT NULL,
    attempt integer NOT NULL DEFAULT 1,
    state text NOT NULL DEFAULT 'running' CHECK (state IN ('running','succeeded')),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    finished_at timestamptz,
    FOREIGN KEY (issue_id,assignment_id) REFERENCES assignment(issue_id,id),
    UNIQUE (assignment_id,attempt), UNIQUE (issue_id,id)
);
CREATE UNIQUE INDEX one_live_run ON run(issue_id) WHERE state='running';
CREATE TABLE artifact (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    issue_id text NOT NULL REFERENCES issue,
    name text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('html','markdown')),
    required boolean NOT NULL DEFAULT true,
    current_revision_id text NOT NULL,
    version integer NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (issue_id,id), UNIQUE (issue_id,name)
);
CREATE TABLE revision (
    id text PRIMARY KEY,
    issue_id text NOT NULL,
    artifact_id text NOT NULL,
    number integer NOT NULL,
    run_id text NOT NULL,
    producer_id text NOT NULL REFERENCES actor,
    previous_id text,
    manifest_digest bytea NOT NULL,
    summary text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (issue_id,run_id) REFERENCES run(issue_id,id),
    FOREIGN KEY (issue_id,artifact_id) REFERENCES artifact(issue_id,id),
    UNIQUE (artifact_id,number), UNIQUE (artifact_id,id), UNIQUE (issue_id,id),
    FOREIGN KEY (artifact_id,previous_id) REFERENCES revision(artifact_id,id)
);
CREATE INDEX revision_feed ON revision(created_at DESC,id);
ALTER TABLE artifact ADD FOREIGN KEY (id,current_revision_id)
    REFERENCES revision(artifact_id,id) DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE assignment ADD FOREIGN KEY (issue_id,base_revision_id) REFERENCES revision(issue_id,id);
CREATE TABLE blob (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    workspace_id uuid NOT NULL REFERENCES workspace,
    bytes bytea NOT NULL,
    digest bytea GENERATED ALWAYS AS (sha256(bytes)) STORED,
    media_type text NOT NULL CHECK (media_type IN ('text/html','text/markdown')),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id,digest)
);
CREATE TABLE revision_file (
    revision_id text REFERENCES revision,
    name text CHECK (name IN ('index.html','report.md')),
    blob_id text NOT NULL REFERENCES blob,
    PRIMARY KEY (revision_id,name)
);
CREATE TABLE review (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    revision_id text NOT NULL REFERENCES revision,
    actor_id text NOT NULL REFERENCES actor,
    verdict text NOT NULL CHECK (verdict IN ('feedback','reject','request_changes','accept')),
    feedback text NOT NULL,
    followup_assignment_id text UNIQUE REFERENCES assignment,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE domain_event (
    event_id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspace,
    issue_id text NOT NULL REFERENCES issue,
    version integer NOT NULL,
    actor_id text NOT NULL REFERENCES actor,
    kind text NOT NULL,
    payload jsonb NOT NULL,
    correlation_id text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (issue_id,version)
);
CREATE TABLE command_receipt (
    workspace_id uuid REFERENCES workspace,
    actor_id text REFERENCES actor,
    operation text,
    idempotency_key text,
    request_digest bytea NOT NULL,
    result jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,actor_id,operation,idempotency_key)
);
CREATE FUNCTION immutable_record() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'immutable record in %', TG_TABLE_NAME;
END $$;
DO $$
DECLARE relation text;
BEGIN
    FOREACH relation IN ARRAY ARRAY['revision','revision_file','blob','scope_version','review','domain_event','command_receipt']
    LOOP
        EXECUTE format('CREATE TRIGGER immutable BEFORE UPDATE OR DELETE ON %I
            FOR EACH ROW EXECUTE FUNCTION immutable_record()',relation);
    END LOOP;
END $$;

WITH w AS (INSERT INTO workspace(name) VALUES ('Black Shores') RETURNING id)
INSERT INTO actor(id,workspace_id,kind,name)
SELECT a.id,w.id,a.kind,a.name FROM w CROSS JOIN
    (VALUES ('owner','human','Owner'),('specialist','specialist','Demo specialist')) a(id,kind,name);
UPDATE workspace SET owner_actor_id='owner' WHERE id=(SELECT workspace_id FROM actor WHERE id='owner');
CREATE VIEW local_workspace AS SELECT id FROM workspace WHERE owner_actor_id='owner';
INSERT INTO profile(id,workspace_id,specialist_actor_id) SELECT 'fake',id,'specialist' FROM local_workspace;
INSERT INTO project(workspace_id,key,name,next_issue_number)
SELECT id,k,n,num FROM local_workspace CROSS JOIN
    (VALUES ('WEB','Atlas',7),('SHOP','Shopping',2)) p(k,n,num);

INSERT INTO issue(id,project_id,number,title,status,priority,position,parent_id,assignee_profile_id,blocked_reason)
SELECT i.id,p.id,i.num,i.title,i.status,i.priority,i.num,i.parent,i.profile,i.reason
FROM (VALUES
 ('dashboard','WEB',1,'Improve dashboard','in_progress','high',NULL,'fake',NULL),
 ('launch','WEB',2,'Prepare launch','in_progress','medium',NULL,NULL,NULL),
 ('copy','WEB',3,'Finish copy','done','none','launch',NULL,NULL),
 ('palette','WEB',4,'Choose palette','blocked','high','launch','fake','Choose a colour palette'),
 ('mobile','WEB',5,'Check mobile layout','todo','medium',NULL,NULL,NULL),
 ('labels','WEB',6,'Review navigation labels','todo','low',NULL,NULL,NULL),
 ('shopping','SHOP',1,'Compare shopping options','in_progress','medium',NULL,'fake',NULL)
) i(id,k,num,title,status,priority,parent,profile,reason)
JOIN project p ON p.key=i.k JOIN local_workspace w ON p.workspace_id=w.id;

CREATE FUNCTION add_scope(target text,description text,criteria text) RETURNS void LANGUAGE sql AS $$
    INSERT INTO scope_version(id,issue_id,description,acceptance_criteria,author_id,digest)
    SELECT current_scope_id,id,$2,$3,'owner',sha256(convert_to(jsonb_build_array(title,$2,$3)::text,'UTF8'))
    FROM issue WHERE id=$1
$$;
SELECT add_scope(id,'','') FROM issue;
WITH a AS (
    INSERT INTO assignment(issue_id,scope_id,profile_id,profile_version,requested_by,instructions)
    SELECT id,current_scope_id,'fake',1,'owner',title FROM issue WHERE id IN ('dashboard','shopping')
    RETURNING id,issue_id
)
INSERT INTO run(issue_id,assignment_id,started_at) SELECT issue_id,id,now()-interval '3 seconds' FROM a;

CREATE VIEW project_json AS
SELECT p.id,p.key,jsonb_build_object('id',p.id,'key',p.key,'name',p.name,'version',p.version) AS doc
FROM project p JOIN local_workspace w ON p.workspace_id=w.id;

CREATE VIEW issue_json AS
SELECT i.id,p.key AS project_key,i.position,jsonb_build_object(
    'id',i.id,'key',p.key||'-'||i.number,'projectKey',p.key,'number',i.number,
    'title',i.title,'description',s.description,'acceptanceCriteria',s.acceptance_criteria,
    'scopeId',i.current_scope_id,'status',i.status,'priority',i.priority,'position',i.position,
    'parentId',i.parent_id,'childIds',ARRAY(SELECT id FROM issue WHERE parent_id=i.id ORDER BY position,id),
    'assignee',CASE WHEN a.id IS NOT NULL THEN jsonb_build_object('id',f.id,'name',a.name) END,
    'blockedReason',i.blocked_reason,'activeRun',EXISTS(SELECT FROM run WHERE issue_id=i.id AND state='running'),
    'version',i.version) AS doc
FROM issue i JOIN project_json p ON p.id=i.project_id JOIN scope_version s ON s.id=i.current_scope_id
LEFT JOIN profile f ON f.id=i.assignee_profile_id LEFT JOIN actor a ON a.id=f.specialist_actor_id;

CREATE VIEW revision_json AS
SELECT r.id,r.artifact_id,r.number,jsonb_build_object(
    'id',r.id,'number',r.number,'previousId',r.previous_id,'runId',r.run_id,'producer',a.name,
    'createdAt',r.created_at,'summary',r.summary,
    'verdict',(SELECT verdict FROM review WHERE revision_id=r.id AND verdict<>'feedback' ORDER BY id DESC LIMIT 1),
    'files',(SELECT jsonb_agg(jsonb_build_object('name',f.name,'mediaType',b.media_type,
        'url','/api/revisions/'||r.id||'/files/'||f.name,'digest',encode(b.digest,'hex')) ORDER BY f.name)
        FROM revision_file f JOIN blob b ON b.id=f.blob_id WHERE f.revision_id=r.id),
    'reviews',coalesce((SELECT jsonb_agg(jsonb_build_object('id',v.id::text,'revisionId',r.id,
        'verdict',v.verdict,'feedback',v.feedback,'createdAt',v.created_at,'author',o.name) ORDER BY v.id)
        FROM review v JOIN actor o ON o.id=v.actor_id WHERE v.revision_id=r.id),'[]')) AS doc
FROM revision r JOIN actor a ON a.id=r.producer_id JOIN issue_json i ON i.id=r.issue_id;

CREATE VIEW artifact_json AS
SELECT a.id,a.issue_id,h.created_at,jsonb_build_object('id',a.id,'issueId',a.issue_id,
    'issueKey',i.doc->>'key','projectKey',i.project_key,'name',a.name,'kind',a.kind,
    'currentRevisionId',a.current_revision_id,
    'revisions',(SELECT jsonb_agg(r.doc ORDER BY r.number) FROM revision_json r WHERE r.artifact_id=a.id)) AS doc
FROM artifact a JOIN issue_json i ON i.id=a.issue_id JOIN revision h ON h.id=a.current_revision_id;
