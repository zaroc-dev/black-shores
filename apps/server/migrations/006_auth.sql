-- Owner authentication and removal of the built-in demonstration data.

CREATE TABLE owner_credential (
    actor_id text PRIMARY KEY REFERENCES actor,
    password_hash text NOT NULL CHECK (password_hash LIKE '$argon2id$%'),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE auth_session (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    actor_id text NOT NULL REFERENCES actor,
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    user_agent text NOT NULL DEFAULT '' CHECK (char_length(user_agent) <= 300),
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz
);
CREATE INDEX auth_session_actor ON auth_session(actor_id) WHERE revoked_at IS NULL;

-- One-time tokens printed by `black-shores create-setup-token`; only digests are stored.
CREATE TABLE auth_setup_token (
    token_hash bytea PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    used_at timestamptz
);

-- Migration 002 seeded example projects (Atlas, Shopping), a demo specialist and
-- fixture runs. Real installations must start empty. Tests and the explicit
-- development fixture mode keep them by setting bs.keep_fixtures for this transaction.
DO $$
BEGIN
    IF coalesce(current_setting('bs.keep_fixtures', true), '') = 'on' THEN
        RETURN;
    END IF;
    -- Fixture rows are protected by immutability and foreign-key triggers. Replica mode
    -- suspends both for this transaction only, so every dependent row is removed explicitly.
    SET LOCAL session_replication_role = replica;

    CREATE TEMP TABLE demo_project ON COMMIT DROP AS
        SELECT id FROM project
        WHERE (key, name) IN (('WEB', 'Atlas'), ('SHOP', 'Shopping'));
    CREATE TEMP TABLE demo_issue ON COMMIT DROP AS
        SELECT id FROM issue
        WHERE project_id IN (SELECT id FROM demo_project)
           OR assignee_profile_id = 'fake'
           OR id IN (SELECT issue_id FROM assignment WHERE profile_id = 'fake');
    CREATE TEMP TABLE demo_revision ON COMMIT DROP AS
        SELECT id FROM revision
        WHERE issue_id IN (SELECT id FROM demo_issue) OR producer_id = 'specialist';

    DELETE FROM review WHERE revision_id IN (SELECT id FROM demo_revision);
    DELETE FROM revision_file WHERE revision_id IN (SELECT id FROM demo_revision);
    DELETE FROM revision WHERE id IN (SELECT id FROM demo_revision);
    DELETE FROM artifact WHERE issue_id IN (SELECT id FROM demo_issue);
    DELETE FROM run WHERE issue_id IN (SELECT id FROM demo_issue);
    DELETE FROM assignment WHERE issue_id IN (SELECT id FROM demo_issue) OR profile_id = 'fake';
    DELETE FROM domain_event WHERE issue_id IN (SELECT id FROM demo_issue);
    DELETE FROM issue_dependency
        WHERE issue_id IN (SELECT id FROM demo_issue)
           OR requires_issue_id IN (SELECT id FROM demo_issue);
    -- Real issues outside the demo projects keep their history; only references to the
    -- demo specialist are cleared.
    UPDATE issue SET assignee_profile_id = NULL
        WHERE assignee_profile_id = 'fake' AND id NOT IN (SELECT id FROM demo_issue);
    DELETE FROM scope_version WHERE issue_id IN (SELECT id FROM demo_issue);
    DELETE FROM issue WHERE id IN (SELECT id FROM demo_issue);
    DELETE FROM planning_event
        WHERE aggregate_id IN (SELECT id::text FROM demo_project)
           OR aggregate_id IN (SELECT id FROM epic WHERE project_id IN (SELECT id FROM demo_project))
           OR actor_id = 'specialist';
    DELETE FROM epic WHERE project_id IN (SELECT id FROM demo_project);
    DELETE FROM project_policy_version WHERE project_id IN (SELECT id FROM demo_project);
    DELETE FROM project WHERE id IN (SELECT id FROM demo_project);
    DELETE FROM command_receipt
        WHERE actor_id = 'specialist'
           OR result #>> '{issue,id}' IN (SELECT id FROM demo_issue)
           OR result #>> '{project,id}' IN (SELECT id::text FROM demo_project);
    DELETE FROM profile WHERE id = 'fake';
    DELETE FROM actor WHERE id = 'specialist';
    DELETE FROM blob b WHERE NOT EXISTS (SELECT FROM revision_file f WHERE f.blob_id = b.id);

    SET LOCAL session_replication_role = origin;
END $$;

-- Foreign keys were not enforced during the cleanup above: verify that no row anywhere
-- references a removed record, so an incomplete cleanup aborts the whole migration.
DO $$
DECLARE
    fk record;
    matched text;
    present text;
    orphans bigint;
BEGIN
    FOR fk IN
        SELECT conrelid::regclass AS child, confrelid::regclass AS parent, conkey, confkey, conname
        FROM pg_constraint WHERE contype = 'f'
    LOOP
        SELECT string_agg(format('c.%I = p.%I', a.attname, b.attname), ' AND '),
               string_agg(format('c.%I IS NOT NULL', a.attname), ' AND ')
        INTO matched, present
        FROM unnest(fk.conkey, fk.confkey) AS k(c, p)
        JOIN pg_attribute a ON a.attrelid = fk.child AND a.attnum = k.c
        JOIN pg_attribute b ON b.attrelid = fk.parent AND b.attnum = k.p;
        EXECUTE format('SELECT count(*) FROM %s c WHERE %s AND NOT EXISTS (SELECT FROM %s p WHERE %s)',
                       fk.child, present, fk.parent, matched)
        INTO orphans;
        IF orphans > 0 THEN
            RAISE EXCEPTION 'demo data cleanup left % orphaned rows in % (%)', orphans, fk.child, fk.conname;
        END IF;
    END LOOP;
END $$;
