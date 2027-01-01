CREATE EXTENSION IF NOT EXISTS pgcrypto;

CREATE TABLE ops_users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE ops_roles (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    key TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL
);

CREATE TABLE ops_user_roles (
    user_id UUID NOT NULL REFERENCES ops_users(id) ON DELETE CASCADE,
    role_id UUID NOT NULL REFERENCES ops_roles(id) ON DELETE RESTRICT,
    granted_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, role_id)
);

CREATE TABLE ops_sessions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES ops_users(id) ON DELETE CASCADE,
    token_hash BYTEA NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ops_sessions_user_expiry_idx ON ops_sessions(user_id, expires_at);

CREATE TABLE ops_hosts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL UNIQUE,
    hostname TEXT NOT NULL,
    platform TEXT NOT NULL,
    architecture TEXT NOT NULL,
    labels JSONB NOT NULL DEFAULT '{}'::jsonb,
    capacity JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'online', 'stale', 'offline', 'maintenance', 'disabled')),
    last_heartbeat_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE ops_agents (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    host_id UUID NOT NULL REFERENCES ops_hosts(id) ON DELETE CASCADE,
    agent_version TEXT NOT NULL,
    public_key BYTEA,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'active', 'revoked')),
    last_seen_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE(host_id)
);

CREATE TABLE ops_agent_enrollment_tokens (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    token_hash BYTEA NOT NULL UNIQUE,
    host_name TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ,
    created_by UUID REFERENCES ops_users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ops_agent_enrollment_expiry_idx ON ops_agent_enrollment_tokens(expires_at)
    WHERE consumed_at IS NULL;

CREATE TABLE ops_repositories (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    provider TEXT NOT NULL DEFAULT 'github',
    provider_id TEXT NOT NULL,
    full_name TEXT NOT NULL,
    default_branch TEXT NOT NULL DEFAULT 'main',
    visibility TEXT NOT NULL DEFAULT 'unknown',
    archived BOOLEAN NOT NULL DEFAULT false,
    synced_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE(provider, provider_id),
    UNIQUE(provider, full_name)
);

CREATE TABLE ops_components (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id UUID NOT NULL REFERENCES ops_repositories(id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    root_path TEXT NOT NULL,
    kind TEXT NOT NULL,
    manifest JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE(repository_id, key)
);

CREATE TABLE ops_jobs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id UUID REFERENCES ops_repositories(id) ON DELETE SET NULL,
    commit_sha TEXT,
    kind TEXT NOT NULL,
    profile TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'scheduled', 'running', 'succeeded', 'failed', 'cancelled', 'expired')),
    requested_by UUID REFERENCES ops_users(id) ON DELETE SET NULL,
    idempotency_key TEXT UNIQUE,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ
);
CREATE INDEX ops_jobs_status_created_idx ON ops_jobs(status, created_at DESC);
CREATE INDEX ops_jobs_repository_commit_idx ON ops_jobs(repository_id, commit_sha);

CREATE TABLE ops_job_attempts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID NOT NULL REFERENCES ops_jobs(id) ON DELETE CASCADE,
    host_id UUID REFERENCES ops_hosts(id) ON DELETE SET NULL,
    attempt_number INTEGER NOT NULL CHECK (attempt_number > 0),
    status TEXT NOT NULL CHECK (status IN ('scheduled', 'running', 'succeeded', 'failed', 'cancelled', 'expired')),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    exit_code INTEGER,
    evidence JSONB NOT NULL DEFAULT '{}'::jsonb,
    UNIQUE(job_id, attempt_number)
);

CREATE TABLE ops_audit_events (
    id BIGSERIAL PRIMARY KEY,
    actor_type TEXT NOT NULL,
    actor_id TEXT,
    action TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT,
    outcome TEXT NOT NULL,
    correlation_id UUID,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ops_audit_events_target_idx ON ops_audit_events(target_type, target_id, occurred_at DESC);
CREATE INDEX ops_audit_events_actor_idx ON ops_audit_events(actor_type, actor_id, occurred_at DESC);

INSERT INTO ops_roles (key, description) VALUES
    ('owner', 'Full control over Chetap Ops'),
    ('admin', 'Manage users, integrations, hosts and jobs'),
    ('operator', 'Operate approved infrastructure and job workflows'),
    ('developer', 'View repositories, runs and previews; request builds'),
    ('reviewer', 'Review previews and approve eligible changes'),
    ('viewer', 'Read-only access')
ON CONFLICT (key) DO NOTHING;
