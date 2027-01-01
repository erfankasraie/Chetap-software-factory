ALTER TABLE ops_repositories
    ADD COLUMN catalog_managed BOOLEAN NOT NULL DEFAULT false;

ALTER TABLE ops_components
    ADD COLUMN catalog_managed BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN manifest_version TEXT,
    ADD COLUMN enabled BOOLEAN NOT NULL DEFAULT true;

CREATE INDEX ops_components_catalog_enabled_idx
    ON ops_components(catalog_managed, enabled, repository_id, key);

CREATE TABLE ops_component_dependencies (
    component_id UUID NOT NULL REFERENCES ops_components(id) ON DELETE CASCADE,
    depends_on_id UUID NOT NULL REFERENCES ops_components(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (component_id, depends_on_id),
    CHECK (component_id <> depends_on_id)
);

CREATE INDEX ops_component_dependencies_dependency_idx
    ON ops_component_dependencies(depends_on_id, component_id);

CREATE TABLE ops_component_catalog_state (
    id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    manifest_version TEXT NOT NULL,
    manifest_sha256 TEXT NOT NULL CHECK (manifest_sha256 ~ '^[0-9a-f]{64}$'),
    repository_count INTEGER NOT NULL CHECK (repository_count >= 0),
    component_count INTEGER NOT NULL CHECK (component_count >= 0),
    synced_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
