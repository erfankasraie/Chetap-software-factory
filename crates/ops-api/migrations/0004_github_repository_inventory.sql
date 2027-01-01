ALTER TABLE ops_repositories
    ADD COLUMN is_private BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN is_fork BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN html_url TEXT,
    ADD COLUMN clone_url TEXT,
    ADD COLUMN pushed_at TIMESTAMPTZ,
    ADD COLUMN provider_updated_at TIMESTAMPTZ,
    ADD COLUMN available BOOLEAN NOT NULL DEFAULT false;

CREATE INDEX ops_repositories_available_idx
    ON ops_repositories(provider, available, full_name);

CREATE TABLE ops_integration_sync_state (
    provider TEXT PRIMARY KEY CHECK (provider IN ('github')),
    last_attempt_at TIMESTAMPTZ,
    last_success_at TIMESTAMPTZ,
    last_error_code TEXT,
    repositories_seen INTEGER NOT NULL DEFAULT 0 CHECK (repositories_seen >= 0)
);

INSERT INTO ops_integration_sync_state (provider)
VALUES ('github')
ON CONFLICT (provider) DO NOTHING;
