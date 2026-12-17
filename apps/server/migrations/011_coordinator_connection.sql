-- Coordinator connection set from the browser (ADR-0023). Only the adapter and address
-- live here; the coordinator's API key is written to a mode-600 file in BS_CONFIG_DIR
-- and never stored in the database. Environment configuration takes precedence.
CREATE TABLE coordinator_connection (
    workspace_id uuid PRIMARY KEY REFERENCES workspace,
    adapter text NOT NULL CHECK (adapter IN ('none', 'hermes')),
    url text CHECK (url IS NULL OR (char_length(url) <= 500 AND url ~ '^https?://')),
    version integer NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (adapter = 'none' OR url IS NOT NULL)
);
