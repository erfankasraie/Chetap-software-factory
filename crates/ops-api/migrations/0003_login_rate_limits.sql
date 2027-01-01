CREATE TABLE ops_login_rate_limits (
    identifier_hash BYTEA PRIMARY KEY
        CHECK (octet_length(identifier_hash) = 32),
    attempt_count INTEGER NOT NULL
        CHECK (attempt_count > 0),
    window_started_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ops_login_rate_limits_updated_idx
    ON ops_login_rate_limits(updated_at);

-- Supports bounded cleanup of expired and revoked sessions without scanning
-- every session row when a maintenance task is introduced.
CREATE INDEX ops_sessions_expired_active_idx
    ON ops_sessions(expires_at)
    WHERE revoked_at IS NULL;
