CREATE TABLE ops_runner_enrollment_tokens (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    token_hash BYTEA NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    host_id UUID NOT NULL REFERENCES ops_hosts(id) ON DELETE CASCADE,
    runner_name TEXT NOT NULL CHECK (length(runner_name) BETWEEN 1 AND 120),
    allowed_profiles TEXT[] NOT NULL
        CHECK (
            cardinality(allowed_profiles) BETWEEN 1 AND 2
            AND allowed_profiles <@ ARRAY['quick', 'full']::TEXT[]
        ),
    max_parallel_jobs SMALLINT NOT NULL DEFAULT 1
        CHECK (max_parallel_jobs BETWEEN 1 AND 4),
    expires_at TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ,
    created_by UUID REFERENCES ops_users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ops_runner_enrollment_expiry_idx
    ON ops_runner_enrollment_tokens(expires_at)
    WHERE consumed_at IS NULL;

CREATE TABLE ops_runners (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    host_id UUID NOT NULL REFERENCES ops_hosts(id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    public_key BYTEA NOT NULL UNIQUE CHECK (octet_length(public_key) = 32),
    allowed_profiles TEXT[] NOT NULL
        CHECK (
            cardinality(allowed_profiles) BETWEEN 1 AND 2
            AND allowed_profiles <@ ARRAY['quick', 'full']::TEXT[]
        ),
    max_parallel_jobs SMALLINT NOT NULL DEFAULT 1
        CHECK (max_parallel_jobs BETWEEN 1 AND 4),
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'revoked')),
    runner_state TEXT NOT NULL DEFAULT 'ready'
        CHECK (runner_state IN ('ready', 'busy', 'draining')),
    last_sequence BIGINT NOT NULL DEFAULT 0 CHECK (last_sequence >= 0),
    last_seen_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE(host_id, name)
);

CREATE INDEX ops_runners_host_status_idx
    ON ops_runners(host_id, status);

CREATE INDEX ops_runners_active_seen_idx
    ON ops_runners(last_seen_at DESC)
    WHERE status = 'active';

ALTER TABLE ops_job_attempts
    ADD COLUMN runner_id UUID REFERENCES ops_runners(id) ON DELETE SET NULL;

CREATE INDEX ops_job_attempts_runner_active_idx
    ON ops_job_attempts(runner_id, status, lease_expires_at)
    WHERE status = 'running';

CREATE INDEX ops_jobs_runner_claim_idx
    ON ops_jobs(profile, next_attempt_at, created_at)
    WHERE status = 'queued';
