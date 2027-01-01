CREATE TABLE ops_repository_manifest_snapshots (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id UUID NOT NULL REFERENCES ops_repositories(id) ON DELETE CASCADE,
    commit_sha TEXT NOT NULL CHECK (commit_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    manifest_path TEXT NOT NULL DEFAULT '.chetap/factory.yaml'
        CHECK (manifest_path = '.chetap/factory.yaml'),
    git_blob_sha TEXT CHECK (
        git_blob_sha IS NULL OR git_blob_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'
    ),
    canonical_digest TEXT CHECK (
        canonical_digest IS NULL OR canonical_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    schema_version INTEGER,
    project_key TEXT,
    project_name TEXT,
    project_version TEXT,
    discovery_status TEXT NOT NULL CHECK (
        discovery_status IN ('valid', 'invalid', 'missing')
    ),
    manifest JSONB,
    validation_errors JSONB NOT NULL DEFAULT '[]'::jsonb
        CHECK (jsonb_typeof(validation_errors) = 'array'),
    validator_version TEXT NOT NULL DEFAULT '1.0.0',
    discovered_by UUID REFERENCES ops_users(id) ON DELETE SET NULL,
    discovered_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE(repository_id, commit_sha, validator_version),
    UNIQUE(id, repository_id),
    CHECK (
        (discovery_status = 'valid'
            AND git_blob_sha IS NOT NULL
            AND canonical_digest IS NOT NULL
            AND schema_version = 1
            AND project_key IS NOT NULL
            AND project_name IS NOT NULL
            AND manifest IS NOT NULL)
        OR
        (discovery_status = 'invalid'
            AND git_blob_sha IS NOT NULL
            AND canonical_digest IS NULL
            AND manifest IS NULL
            AND jsonb_array_length(validation_errors) > 0)
        OR
        (discovery_status = 'missing'
            AND git_blob_sha IS NULL
            AND canonical_digest IS NULL
            AND schema_version IS NULL
            AND manifest IS NULL
            AND jsonb_array_length(validation_errors) = 0)
    )
);

CREATE INDEX ops_repository_manifest_snapshots_history_idx
    ON ops_repository_manifest_snapshots(repository_id, discovered_at DESC);

CREATE INDEX ops_repository_manifest_snapshots_digest_idx
    ON ops_repository_manifest_snapshots(repository_id, canonical_digest);

CREATE TABLE ops_repository_manifest_state (
    repository_id UUID PRIMARY KEY REFERENCES ops_repositories(id) ON DELETE CASCADE,
    latest_snapshot_id UUID,
    approved_snapshot_id UUID,
    status TEXT NOT NULL DEFAULT 'never_discovered' CHECK (
        status IN ('never_discovered', 'valid', 'invalid', 'missing', 'provider_error')
    ),
    approval_state TEXT NOT NULL DEFAULT 'none' CHECK (
        approval_state IN ('none', 'pending', 'approved', 'blocked')
    ),
    last_attempt_at TIMESTAMPTZ,
    last_discovered_at TIMESTAMPTZ,
    approved_at TIMESTAMPTZ,
    approved_by UUID REFERENCES ops_users(id) ON DELETE SET NULL,
    last_error_code TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (latest_snapshot_id, repository_id)
        REFERENCES ops_repository_manifest_snapshots(id, repository_id),
    FOREIGN KEY (approved_snapshot_id, repository_id)
        REFERENCES ops_repository_manifest_snapshots(id, repository_id)
);

CREATE INDEX ops_repository_manifest_state_approval_idx
    ON ops_repository_manifest_state(approval_state, status, updated_at DESC);

CREATE TABLE ops_repository_manifest_components (
    snapshot_id UUID NOT NULL REFERENCES ops_repository_manifest_snapshots(id) ON DELETE CASCADE,
    component_key TEXT NOT NULL CHECK (component_key ~ '^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$'),
    component_name TEXT NOT NULL,
    component_type TEXT NOT NULL,
    root_path TEXT NOT NULL,
    component JSONB NOT NULL CHECK (jsonb_typeof(component) = 'object'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY(snapshot_id, component_key)
);

CREATE INDEX ops_repository_manifest_components_type_idx
    ON ops_repository_manifest_components(component_type, component_key);

COMMENT ON TABLE ops_repository_manifest_snapshots IS
    'Immutable observations of .chetap/factory.yaml at an exact Git commit. Snapshots are not execution permissions.';
COMMENT ON TABLE ops_repository_manifest_state IS
    'Tracks the latest observed snapshot and the separately approved baseline for each repository.';
COMMENT ON TABLE ops_repository_manifest_components IS
    'Versioned component catalog rows materialized only from an explicitly approved repository Manifest snapshot.';
