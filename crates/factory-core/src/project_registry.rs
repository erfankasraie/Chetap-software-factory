use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, params};
use thiserror::Error;
use uuid::Uuid;

const SCHEMA_VERSION: i64 = 3;
const PROVIDER_CONNECTIONS_SCHEMA: &str = "CREATE TABLE factory_provider_connections (
    id TEXT PRIMARY KEY NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('github', 'cloudflare')),
    external_account_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    granted_scopes_json TEXT NOT NULL,
    capabilities_json TEXT NOT NULL,
    resources_json TEXT NOT NULL,
    credential_ref TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL CHECK (status IN ('pending_verification', 'connected', 'needs_attention')),
    connected_at_unix INTEGER NOT NULL,
    last_verified_at_unix INTEGER,
    expires_at_unix INTEGER,
    has_refresh_token INTEGER NOT NULL DEFAULT 0 CHECK (has_refresh_token IN (0, 1)),
    refresh_token_expires_at_unix INTEGER,
    UNIQUE(provider, external_account_id)
);
CREATE INDEX idx_factory_provider_connections_provider
    ON factory_provider_connections(provider, status);";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub id: String,
    pub name: String,
    pub root_path: PathBuf,
    pub created_at_unix: i64,
}

#[derive(Debug, Error)]
pub enum FactoryCoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("project path is not a directory: {0}")]
    NotDirectory(PathBuf),
    #[error("project path is not a Git working tree: {0}")]
    NotGitWorkingTree(PathBuf),
    #[error("project name must contain 1 to 128 non-control characters")]
    InvalidProjectName,
    #[error("system clock is before the Unix epoch")]
    InvalidSystemTime,
    #[error("database schema version {0} is newer than this Factory supports")]
    UnsupportedSchemaVersion(i64),
    #[error("provider connection metadata is invalid")]
    InvalidProviderMetadata,
    #[error("provider metadata serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub struct LocalStore {
    pub(crate) connection: Connection,
}

impl LocalStore {
    /// Open or create the local Factory database at the supplied path.
    pub fn open(database_path: impl AsRef<Path>) -> Result<Self, FactoryCoreError> {
        let database_path = database_path.as_ref();
        if let Some(parent) = database_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }

        let connection = Connection::open(database_path)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "journal_mode", "WAL")?;

        let mut store = Self { connection };
        store.migrate()?;
        Ok(store)
    }

    /// Register an existing Git working tree without modifying its contents.
    /// Registering the same canonical path twice returns the existing record.
    pub fn register_project(
        &mut self,
        root: impl AsRef<Path>,
        requested_name: Option<&str>,
    ) -> Result<ProjectRecord, FactoryCoreError> {
        let root = root.as_ref().canonicalize()?;
        if !root.is_dir() {
            return Err(FactoryCoreError::NotDirectory(root));
        }
        if !root.join(".git").exists() {
            return Err(FactoryCoreError::NotGitWorkingTree(root));
        }

        let name = match requested_name {
            Some(value) => value.trim().to_owned(),
            None => root
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("project")
                .to_owned(),
        };
        if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
            return Err(FactoryCoreError::InvalidProjectName);
        }

        if let Some(existing) = self.find_by_root(&root)? {
            return Ok(existing);
        }

        let created_at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| FactoryCoreError::InvalidSystemTime)?
            .as_secs() as i64;
        let record = ProjectRecord {
            id: Uuid::new_v4().to_string(),
            name,
            root_path: root,
            created_at_unix,
        };

        self.connection.execute(
            "INSERT INTO factory_projects (id, name, root_path, created_at_unix) VALUES (?1, ?2, ?3, ?4)",
            params![
                record.id,
                record.name,
                record.root_path.to_string_lossy().as_ref(),
                record.created_at_unix
            ],
        )?;

        Ok(record)
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectRecord>, FactoryCoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, root_path, created_at_unix
             FROM factory_projects
             ORDER BY name COLLATE NOCASE, root_path",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ProjectRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                root_path: PathBuf::from(row.get::<_, String>(2)?),
                created_at_unix: row.get(3)?,
            })
        })?;

        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Remove only the Factory's project registration; never delete project files.
    pub fn unregister_project(&mut self, project_id: &str) -> Result<bool, FactoryCoreError> {
        let changed = self.connection.execute(
            "DELETE FROM factory_projects WHERE id = ?1",
            params![project_id],
        )?;
        Ok(changed > 0)
    }

    fn find_by_root(&self, root: &Path) -> Result<Option<ProjectRecord>, FactoryCoreError> {
        self.connection
            .query_row(
                "SELECT id, name, root_path, created_at_unix
                 FROM factory_projects WHERE root_path = ?1",
                params![root.to_string_lossy().as_ref()],
                |row| {
                    Ok(ProjectRecord {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        root_path: PathBuf::from(row.get::<_, String>(2)?),
                        created_at_unix: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    fn migrate(&mut self) -> Result<(), FactoryCoreError> {
        let version: i64 = self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(FactoryCoreError::UnsupportedSchemaVersion(version));
        }
        if version == 0 {
            let transaction = self.connection.transaction()?;
            transaction.execute_batch(
                "CREATE TABLE factory_projects (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL,
                    root_path TEXT NOT NULL UNIQUE,
                    created_at_unix INTEGER NOT NULL
                );
                CREATE INDEX idx_factory_projects_name
                    ON factory_projects(name COLLATE NOCASE);",
            )?;
            transaction.execute_batch(PROVIDER_CONNECTIONS_SCHEMA)?;
            transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            transaction.commit()?;
        } else if version == 1 {
            let transaction = self.connection.transaction()?;
            transaction.execute_batch(PROVIDER_CONNECTIONS_SCHEMA)?;
            transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            transaction.commit()?;
        } else if version == 2 {
            let transaction = self.connection.transaction()?;
            transaction.execute_batch(
                "ALTER TABLE factory_provider_connections
                    ADD COLUMN has_refresh_token INTEGER NOT NULL DEFAULT 0
                    CHECK (has_refresh_token IN (0, 1));
                 ALTER TABLE factory_provider_connections
                    ADD COLUMN refresh_token_expires_at_unix INTEGER;",
            )?;
            transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            transaction.commit()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{FactoryCoreError, LocalStore};
    use std::fs;

    #[test]
    fn registers_and_lists_git_working_trees_without_modifying_them() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let project = temp.path().join("sample-project");
        fs::create_dir_all(project.join(".git")).expect("git marker");
        fs::write(project.join("README.md"), "# Sample").expect("project file");
        let database = temp.path().join("factory").join("factory.sqlite3");

        let mut store = LocalStore::open(&database).expect("open local store");
        let registered = store
            .register_project(&project, None)
            .expect("register project");
        let repeated = store
            .register_project(&project, None)
            .expect("idempotent registration");

        assert_eq!(registered, repeated);
        assert_eq!(registered.name, "sample-project");
        assert_eq!(
            store.list_projects().expect("list projects"),
            vec![registered]
        );
        assert_eq!(
            fs::read_to_string(project.join("README.md")).expect("read original file"),
            "# Sample"
        );
    }

    #[test]
    fn unregister_removes_only_the_registry_record() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let project = temp.path().join("sample-project");
        fs::create_dir_all(project.join(".git")).expect("git marker");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let registered = store
            .register_project(&project, Some("Sample"))
            .expect("register project");

        assert!(
            store
                .unregister_project(&registered.id)
                .expect("unregister")
        );
        assert!(store.list_projects().expect("list projects").is_empty());
        assert!(project.join(".git").is_dir());
    }

    #[test]
    fn rejects_non_git_directories() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let project = temp.path().join("not-a-repository");
        fs::create_dir_all(&project).expect("project directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");

        assert!(matches!(
            store.register_project(&project, None),
            Err(FactoryCoreError::NotGitWorkingTree(_))
        ));
    }

    #[test]
    fn migrates_schema_v1_to_v3_without_losing_project_registrations() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let database = temp.path().join("factory.sqlite3");
        {
            let connection = rusqlite::Connection::open(&database).expect("legacy database");
            connection
                .execute_batch(
                    "CREATE TABLE factory_projects (
                        id TEXT PRIMARY KEY NOT NULL,
                        name TEXT NOT NULL,
                        root_path TEXT NOT NULL UNIQUE,
                        created_at_unix INTEGER NOT NULL
                    );
                    INSERT INTO factory_projects
                        (id, name, root_path, created_at_unix)
                    VALUES ('project-1', 'Existing project', '/tmp/project', 100);
                    PRAGMA user_version = 1;",
                )
                .expect("create schema v1");
        }

        let store = LocalStore::open(&database).expect("migrate local store");
        let projects = store.list_projects().expect("retained projects");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].id, "project-1");
        assert!(
            store
                .list_provider_connections()
                .expect("new provider table")
                .is_empty()
        );
    }

    #[test]
    fn migrates_schema_v2_to_v3_without_losing_provider_connections() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let database = temp.path().join("factory.sqlite3");
        {
            let connection = rusqlite::Connection::open(&database).expect("legacy database");
            connection
                .execute_batch(
                    "CREATE TABLE factory_projects (
                        id TEXT PRIMARY KEY NOT NULL,
                        name TEXT NOT NULL,
                        root_path TEXT NOT NULL UNIQUE,
                        created_at_unix INTEGER NOT NULL
                    );
                    CREATE TABLE factory_provider_connections (
                        id TEXT PRIMARY KEY NOT NULL,
                        provider TEXT NOT NULL CHECK (provider IN ('github', 'cloudflare')),
                        external_account_id TEXT NOT NULL,
                        display_name TEXT NOT NULL,
                        granted_scopes_json TEXT NOT NULL,
                        capabilities_json TEXT NOT NULL,
                        resources_json TEXT NOT NULL,
                        credential_ref TEXT NOT NULL UNIQUE,
                        status TEXT NOT NULL CHECK (status IN ('pending_verification', 'connected', 'needs_attention')),
                        connected_at_unix INTEGER NOT NULL,
                        last_verified_at_unix INTEGER,
                        expires_at_unix INTEGER,
                        UNIQUE(provider, external_account_id)
                    );
                    INSERT INTO factory_provider_connections (
                        id, provider, external_account_id, display_name,
                        granted_scopes_json, capabilities_json, resources_json,
                        credential_ref, status, connected_at_unix,
                        last_verified_at_unix, expires_at_unix
                    ) VALUES (
                        'connection-1', 'cloudflare', 'cf-user-1', 'Cloudflare',
                        '[\"account-settings.read\"]', '[\"cloudflare_read_accounts\"]', '[]',
                        '11111111-1111-4111-8111-111111111111', 'connected',
                        100, 110, 200
                    );
                    PRAGMA user_version = 2;",
                )
                .expect("create schema v2");
        }

        let store = LocalStore::open(&database).expect("migrate local store");
        let connections = store
            .list_provider_connections()
            .expect("retained provider connection");
        assert_eq!(connections.len(), 1);
        assert_eq!(connections[0].id, "connection-1");
        assert_eq!(connections[0].external_account_id, "cf-user-1");
        assert!(!connections[0].has_refresh_token);
        assert_eq!(connections[0].refresh_token_expires_at_unix, None);
    }

    #[test]
    fn rejects_invalid_names() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let project = temp.path().join("sample-project");
        fs::create_dir_all(project.join(".git")).expect("git marker");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");

        assert!(matches!(
            store.register_project(&project, Some("  ")),
            Err(FactoryCoreError::InvalidProjectName)
        ));
    }
}
