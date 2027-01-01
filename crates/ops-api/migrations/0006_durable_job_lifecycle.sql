ALTER TABLE ops_jobs
    ADD COLUMN request_fingerprint BYTEA
        CHECK (request_fingerprint IS NULL OR octet_length(request_fingerprint) = 32),
    ADD COLUMN max_attempts SMALLINT NOT NULL DEFAULT 3
        CHECK (max_attempts BETWEEN 1 AND 5),
    ADD COLUMN retry_count SMALLINT NOT NULL DEFAULT 0
        CHECK (retry_count >= 0 AND retry_count < 5),
    ADD COLUMN next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ADD COLUMN cancel_requested_at TIMESTAMPTZ,
    ADD COLUMN failure_code TEXT
        CHECK (failure_code IS NULL OR failure_code ~ '^[a-z0-9_]{1,80}$'),
    ADD COLUMN updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

ALTER TABLE ops_job_attempts
    ADD COLUMN lease_owner TEXT
        CHECK (lease_owner IS NULL OR length(lease_owner) BETWEEN 1 AND 160),
    ADD COLUMN lease_token_hash BYTEA
        CHECK (lease_token_hash IS NULL OR octet_length(lease_token_hash) = 32),
    ADD COLUMN lease_expires_at TIMESTAMPTZ,
    ADD COLUMN heartbeat_at TIMESTAMPTZ,
    ADD COLUMN failure_code TEXT
        CHECK (failure_code IS NULL OR failure_code ~ '^[a-z0-9_]{1,80}$'),
    ADD COLUMN updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ADD CONSTRAINT ops_job_attempt_lease_fields_check CHECK (
        (lease_owner IS NULL AND lease_token_hash IS NULL AND lease_expires_at IS NULL)
        OR
        (lease_owner IS NOT NULL AND lease_token_hash IS NOT NULL AND lease_expires_at IS NOT NULL)
    );

CREATE UNIQUE INDEX ops_job_attempts_one_active_idx
    ON ops_job_attempts(job_id)
    WHERE status IN ('scheduled', 'running');

CREATE INDEX ops_job_attempts_lease_expiry_idx
    ON ops_job_attempts(lease_expires_at)
    WHERE status = 'running' AND lease_expires_at IS NOT NULL;

CREATE INDEX ops_jobs_queue_due_idx
    ON ops_jobs(next_attempt_at, created_at)
    WHERE status = 'queued';

CREATE INDEX ops_jobs_requester_created_idx
    ON ops_jobs(requested_by, created_at DESC);

CREATE INDEX ops_jobs_cancel_requested_idx
    ON ops_jobs(cancel_requested_at)
    WHERE cancel_requested_at IS NOT NULL;
