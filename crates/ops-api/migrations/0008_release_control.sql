CREATE TABLE ops_release_artifacts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id UUID NOT NULL REFERENCES ops_repositories(id) ON DELETE RESTRICT,
    release_unit TEXT NOT NULL CHECK (length(release_unit) BETWEEN 1 AND 80),
    artifact_key TEXT NOT NULL CHECK (length(artifact_key) BETWEEN 1 AND 120),
    image_id TEXT NOT NULL CHECK (image_id ~ '^sha256:[0-9a-f]{64}$'),
    source_commit_sha TEXT NOT NULL CHECK (source_commit_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    manifest_version TEXT NOT NULL,
    manifest_sha256 TEXT NOT NULL CHECK (manifest_sha256 ~ '^[0-9a-f]{64}$'),
    validation_run_url TEXT NOT NULL CHECK (validation_run_url LIKE 'https://github.com/%'),
    validation_status TEXT NOT NULL CHECK (validation_status = 'passed'),
    attestation_sha256 TEXT NOT NULL CHECK (attestation_sha256 ~ '^[0-9a-f]{64}$'),
    registered_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (repository_id, release_unit, image_id)
);
CREATE INDEX ops_release_artifacts_latest_idx
    ON ops_release_artifacts(repository_id, release_unit, registered_at DESC);

CREATE TABLE ops_release_unit_state (
    repository_id UUID NOT NULL REFERENCES ops_repositories(id) ON DELETE RESTRICT,
    release_unit TEXT NOT NULL CHECK (length(release_unit) BETWEEN 1 AND 80),
    artifact_key TEXT NOT NULL CHECK (length(artifact_key) BETWEEN 1 AND 120),
    service TEXT NOT NULL CHECK (length(service) BETWEEN 1 AND 63),
    current_image_id TEXT CHECK (current_image_id IS NULL OR current_image_id ~ '^sha256:[0-9a-f]{64}$'),
    previous_image_id TEXT CHECK (previous_image_id IS NULL OR previous_image_id ~ '^sha256:[0-9a-f]{64}$'),
    current_artifact_id UUID REFERENCES ops_release_artifacts(id) ON DELETE SET NULL,
    previous_artifact_id UUID REFERENCES ops_release_artifacts(id) ON DELETE SET NULL,
    observed_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (repository_id, release_unit)
);

CREATE TABLE ops_release_operations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id UUID NOT NULL REFERENCES ops_repositories(id) ON DELETE RESTRICT,
    release_unit TEXT NOT NULL CHECK (length(release_unit) BETWEEN 1 AND 80),
    operation TEXT NOT NULL CHECK (operation IN ('promote', 'rollback')),
    target_artifact_id UUID REFERENCES ops_release_artifacts(id) ON DELETE RESTRICT,
    target_image_id TEXT NOT NULL CHECK (target_image_id ~ '^sha256:[0-9a-f]{64}$'),
    expected_current_image_id TEXT NOT NULL CHECK (expected_current_image_id ~ '^sha256:[0-9a-f]{64}$'),
    requested_by UUID REFERENCES ops_users(id) ON DELETE SET NULL,
    approved_by UUID REFERENCES ops_users(id) ON DELETE SET NULL,
    status TEXT NOT NULL DEFAULT 'pending_approval'
        CHECK (status IN ('pending_approval', 'executing', 'succeeded', 'failed', 'unknown', 'rejected')),
    reason TEXT,
    result_code TEXT,
    result_summary TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    approved_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ops_release_operations_history_idx
    ON ops_release_operations(repository_id, release_unit, created_at DESC);
CREATE UNIQUE INDEX ops_release_operations_one_active_idx
    ON ops_release_operations(repository_id, release_unit)
    WHERE status IN ('pending_approval', 'executing');
CREATE INDEX ops_release_operations_pending_idx
    ON ops_release_operations(status, created_at)
    WHERE status = 'pending_approval';
