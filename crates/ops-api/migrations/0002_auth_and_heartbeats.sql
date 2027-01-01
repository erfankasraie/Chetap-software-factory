ALTER TABLE ops_users
    ADD COLUMN password_hash TEXT NOT NULL DEFAULT '',
    ADD COLUMN last_login_at TIMESTAMPTZ;

ALTER TABLE ops_agents
    ADD COLUMN last_sequence BIGINT NOT NULL DEFAULT 0
        CHECK (last_sequence >= 0);

CREATE TABLE ops_host_heartbeats (
    id BIGSERIAL PRIMARY KEY,
    agent_id UUID NOT NULL REFERENCES ops_agents(id) ON DELETE CASCADE,
    sequence BIGINT NOT NULL CHECK (sequence > 0),
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    UNIQUE (agent_id, sequence)
);

CREATE INDEX ops_host_heartbeats_agent_received_idx
    ON ops_host_heartbeats(agent_id, received_at DESC);

CREATE INDEX ops_agents_active_host_idx
    ON ops_agents(host_id)
    WHERE status = 'active';
