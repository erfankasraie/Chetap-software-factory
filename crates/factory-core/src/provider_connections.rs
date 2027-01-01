use std::{
    collections::HashSet,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::credential_store::{CredentialRef, CredentialStore, CredentialStoreError};

use super::{FactoryCoreError, LocalStore};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    GitHub,
    Cloudflare,
}

impl ProviderKind {
    fn as_db_value(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Cloudflare => "cloudflare",
        }
    }

    fn from_db_value(value: &str) -> Result<Self, FactoryCoreError> {
        match value {
            "github" => Ok(Self::GitHub),
            "cloudflare" => Ok(Self::Cloudflare),
            _ => Err(FactoryCoreError::InvalidProviderMetadata),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCapability {
    GitHubReadRepositories,
    GitHubReadPullRequests,
    GitHubPushBranches,
    GitHubCreatePullRequests,
    GitHubPublishChecks,
    CloudflareReadAccounts,
    CloudflareReadZones,
    CloudflareDeployWorkers,
    CloudflareDeployPages,
    CloudflareManageDns,
    CloudflareManageTunnels,
}

impl ProviderCapability {
    fn provider(self) -> ProviderKind {
        match self {
            Self::GitHubReadRepositories
            | Self::GitHubReadPullRequests
            | Self::GitHubPushBranches
            | Self::GitHubCreatePullRequests
            | Self::GitHubPublishChecks => ProviderKind::GitHub,
            Self::CloudflareReadAccounts
            | Self::CloudflareReadZones
            | Self::CloudflareDeployWorkers
            | Self::CloudflareDeployPages
            | Self::CloudflareManageDns
            | Self::CloudflareManageTunnels => ProviderKind::Cloudflare,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderResourceKind {
    GitHubInstallation,
    GitHubRepository,
    CloudflareAccount,
    CloudflareZone,
    CloudflarePagesProject,
    CloudflareWorker,
}

impl ProviderResourceKind {
    fn provider(self) -> ProviderKind {
        match self {
            Self::GitHubInstallation | Self::GitHubRepository => ProviderKind::GitHub,
            Self::CloudflareAccount
            | Self::CloudflareZone
            | Self::CloudflarePagesProject
            | Self::CloudflareWorker => ProviderKind::Cloudflare,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderResource {
    pub kind: ProviderResourceKind,
    pub external_id: String,
    pub display_name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderConnectionStatus {
    PendingVerification,
    Connected,
    NeedsAttention,
}

impl ProviderConnectionStatus {
    fn from_db_value(value: &str) -> Result<Self, FactoryCoreError> {
        match value {
            "pending_verification" => Ok(Self::PendingVerification),
            "connected" => Ok(Self::Connected),
            "needs_attention" => Ok(Self::NeedsAttention),
            _ => Err(FactoryCoreError::InvalidProviderMetadata),
        }
    }
}

/// Safe, non-secret metadata used to create or reconnect a provider account.
pub struct ProviderConnectionDraft {
    pub provider: ProviderKind,
    pub external_account_id: String,
    pub display_name: String,
    pub granted_scopes: Vec<String>,
    pub capabilities: Vec<ProviderCapability>,
    pub resources: Vec<ProviderResource>,
    pub credential_ref: CredentialRef,
    pub expires_at_unix: Option<i64>,
    pub has_refresh_token: bool,
    pub refresh_token_expires_at_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConnectionSaveResult {
    pub connection: ProviderConnection,
    /// The caller must remove this old secret from CredentialStore after a successful save.
    pub replaced_credential_ref: Option<CredentialRef>,
}

impl ProviderConnectionSaveResult {
    /// Remove the previous OS credential after the replacement metadata is committed.
    pub fn cleanup_replaced_credential(
        &self,
        credential_store: &impl CredentialStore,
    ) -> Result<(), CredentialStoreError> {
        if let Some(reference) = self.replaced_credential_ref.as_ref() {
            credential_store.delete_secret(reference)?;
        }
        Ok(())
    }
}

/// A persisted provider connection. The credential reference is intentionally
/// private and its Debug implementation is redacted by CredentialRef.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConnection {
    pub id: String,
    pub provider: ProviderKind,
    pub external_account_id: String,
    pub display_name: String,
    pub granted_scopes: Vec<String>,
    pub capabilities: Vec<ProviderCapability>,
    pub resources: Vec<ProviderResource>,
    pub status: ProviderConnectionStatus,
    pub connected_at_unix: i64,
    pub last_verified_at_unix: Option<i64>,
    pub expires_at_unix: Option<i64>,
    pub has_refresh_token: bool,
    pub refresh_token_expires_at_unix: Option<i64>,
    pub(crate) credential_ref: CredentialRef,
}

impl ProviderConnection {
    /// Opaque OS credential-store reference. It is not the secret itself.
    pub fn credential_reference(&self) -> &CredentialRef {
        &self.credential_ref
    }
}

impl LocalStore {
    /// Persist connection metadata only. Secret bytes remain in CredentialStore.
    /// Reconnecting the same provider identity rotates its credential reference.
    pub fn save_provider_connection(
        &mut self,
        draft: ProviderConnectionDraft,
    ) -> Result<ProviderConnectionSaveResult, FactoryCoreError> {
        validate_draft(&draft)?;
        let previous_credential_ref = self
            .get_provider_connection_by_identity(draft.provider, &draft.external_account_id)?
            .map(|connection| connection.credential_ref);

        let connected_at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| FactoryCoreError::InvalidSystemTime)?
            .as_secs() as i64;
        let id = Uuid::new_v4().to_string();
        let scopes_json = serde_json::to_string(&draft.granted_scopes)?;
        let capabilities_json = serde_json::to_string(&draft.capabilities)?;
        let resources_json = serde_json::to_string(&draft.resources)?;

        self.connection.execute(
            "INSERT INTO factory_provider_connections (
                id, provider, external_account_id, display_name,
                granted_scopes_json, capabilities_json, resources_json,
                credential_ref, status, connected_at_unix,
                last_verified_at_unix, expires_at_unix, has_refresh_token,
                refresh_token_expires_at_unix
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending_verification', ?9, NULL, ?10, ?11, ?12)
             ON CONFLICT(provider, external_account_id) DO UPDATE SET
                display_name = excluded.display_name,
                granted_scopes_json = excluded.granted_scopes_json,
                capabilities_json = excluded.capabilities_json,
                resources_json = excluded.resources_json,
                credential_ref = excluded.credential_ref,
                status = 'pending_verification',
                connected_at_unix = excluded.connected_at_unix,
                last_verified_at_unix = NULL,
                expires_at_unix = excluded.expires_at_unix,
                has_refresh_token = excluded.has_refresh_token,
                refresh_token_expires_at_unix = excluded.refresh_token_expires_at_unix",
            params![
                id,
                draft.provider.as_db_value(),
                draft.external_account_id,
                draft.display_name,
                scopes_json,
                capabilities_json,
                resources_json,
                draft.credential_ref.as_str(),
                connected_at_unix,
                draft.expires_at_unix,
                draft.has_refresh_token,
                draft.refresh_token_expires_at_unix,
            ],
        )?;

        let connection = self
            .get_provider_connection_by_identity(draft.provider, &draft.external_account_id)?
            .ok_or(FactoryCoreError::InvalidProviderMetadata)?;
        let replaced_credential_ref =
            previous_credential_ref.filter(|old| old != &connection.credential_ref);

        Ok(ProviderConnectionSaveResult {
            connection,
            replaced_credential_ref,
        })
    }

    pub fn list_provider_connections(&self) -> Result<Vec<ProviderConnection>, FactoryCoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, provider, external_account_id, display_name,
                    granted_scopes_json, capabilities_json, resources_json,
                    credential_ref, status, connected_at_unix,
                    last_verified_at_unix, expires_at_unix, has_refresh_token,
                    refresh_token_expires_at_unix
             FROM factory_provider_connections
             ORDER BY provider, display_name COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], connection_from_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_provider_connection(
        &self,
        connection_id: &str,
    ) -> Result<Option<ProviderConnection>, FactoryCoreError> {
        self.connection
            .query_row(
                "SELECT id, provider, external_account_id, display_name,
                        granted_scopes_json, capabilities_json, resources_json,
                        credential_ref, status, connected_at_unix,
                        last_verified_at_unix, expires_at_unix, has_refresh_token,
                        refresh_token_expires_at_unix
                 FROM factory_provider_connections WHERE id = ?1",
                params![connection_id],
                connection_from_row,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Change selected resources without widening provider-derived capabilities.
    pub fn update_provider_resources(
        &mut self,
        connection_id: &str,
        resources: Vec<ProviderResource>,
    ) -> Result<bool, FactoryCoreError> {
        let Some(connection) = self.get_provider_connection(connection_id)? else {
            return Ok(false);
        };
        validate_selection(connection.provider, &connection.capabilities, &resources)?;
        let resources_json = serde_json::to_string(&resources)?;
        let changed = self.connection.execute(
            "UPDATE factory_provider_connections
             SET resources_json = ?2
             WHERE id = ?1",
            params![connection_id, resources_json],
        )?;
        Ok(changed > 0)
    }

    /// Persist capabilities derived by a provider adapter after it has verified
    /// each selected resource against the authenticated provider API.
    pub fn update_verified_provider_selection(
        &mut self,
        connection_id: &str,
        capabilities: Vec<ProviderCapability>,
        resources: Vec<ProviderResource>,
    ) -> Result<bool, FactoryCoreError> {
        let Some(connection) = self.get_provider_connection(connection_id)? else {
            return Ok(false);
        };
        validate_selection(connection.provider, &capabilities, &resources)?;
        let capabilities_json = serde_json::to_string(&capabilities)?;
        let resources_json = serde_json::to_string(&resources)?;
        let changed = self.connection.execute(
            "UPDATE factory_provider_connections
             SET capabilities_json = ?2, resources_json = ?3
             WHERE id = ?1",
            params![connection_id, capabilities_json, resources_json],
        )?;
        Ok(changed > 0)
    }

    /// Mark expired credentials as requiring user attention before provider requests run.
    pub fn mark_expired_provider_connections_needs_attention(
        &mut self,
        now_unix: i64,
    ) -> Result<usize, FactoryCoreError> {
        let changed = self.connection.execute(
            "UPDATE factory_provider_connections
             SET status = 'needs_attention'
             WHERE expires_at_unix IS NOT NULL
               AND expires_at_unix <= ?1
               AND (
                    has_refresh_token = 0
                    OR (
                        refresh_token_expires_at_unix IS NOT NULL
                        AND refresh_token_expires_at_unix <= ?1
                    )
               )
               AND status != 'needs_attention'",
            params![now_unix],
        )?;
        Ok(changed)
    }

    /// Save fresh token lifetimes after a successful provider refresh.
    /// The connection remains connected only after the caller verifies the new access token.
    pub fn update_provider_token_lifetime(
        &mut self,
        connection_id: &str,
        access_expires_at_unix: Option<i64>,
        has_refresh_token: bool,
        refresh_expires_at_unix: Option<i64>,
    ) -> Result<bool, FactoryCoreError> {
        if !has_refresh_token && refresh_expires_at_unix.is_some() {
            return Err(FactoryCoreError::InvalidProviderMetadata);
        }
        let changed = self.connection.execute(
            "UPDATE factory_provider_connections
             SET expires_at_unix = ?2,
                 has_refresh_token = ?3,
                 refresh_token_expires_at_unix = ?4
             WHERE id = ?1",
            params![
                connection_id,
                access_expires_at_unix,
                has_refresh_token,
                refresh_expires_at_unix
            ],
        )?;
        Ok(changed > 0)
    }

    /// Atomically point a connection at a newly persisted OS credential.
    /// The caller must verify the new token, then delete the returned old reference.
    pub fn rotate_provider_credential(
        &mut self,
        connection_id: &str,
        new_credential_ref: CredentialRef,
        access_expires_at_unix: Option<i64>,
        has_refresh_token: bool,
        refresh_expires_at_unix: Option<i64>,
    ) -> Result<Option<CredentialRef>, FactoryCoreError> {
        if !has_refresh_token && refresh_expires_at_unix.is_some() {
            return Err(FactoryCoreError::InvalidProviderMetadata);
        }
        let Some(current) = self.get_provider_connection(connection_id)? else {
            return Ok(None);
        };
        let old_reference = current.credential_ref;
        self.connection.execute(
            "UPDATE factory_provider_connections
             SET credential_ref = ?2,
                 status = 'pending_verification',
                 last_verified_at_unix = NULL,
                 expires_at_unix = ?3,
                 has_refresh_token = ?4,
                 refresh_token_expires_at_unix = ?5
             WHERE id = ?1",
            params![
                connection_id,
                new_credential_ref.as_str(),
                access_expires_at_unix,
                has_refresh_token,
                refresh_expires_at_unix
            ],
        )?;
        Ok(Some(old_reference))
    }

    /// Mark a connection healthy only after a real provider API verification succeeds.
    pub fn mark_provider_connection_verified(
        &mut self,
        connection_id: &str,
        verified_at_unix: i64,
        expires_at_unix: Option<i64>,
    ) -> Result<bool, FactoryCoreError> {
        let changed = self.connection.execute(
            "UPDATE factory_provider_connections
             SET status = 'connected',
                 last_verified_at_unix = ?2,
                 expires_at_unix = ?3
             WHERE id = ?1",
            params![connection_id, verified_at_unix, expires_at_unix],
        )?;
        Ok(changed > 0)
    }

    pub fn mark_provider_connection_needs_attention(
        &mut self,
        connection_id: &str,
    ) -> Result<bool, FactoryCoreError> {
        let changed = self.connection.execute(
            "UPDATE factory_provider_connections
             SET status = 'needs_attention'
             WHERE id = ?1",
            params![connection_id],
        )?;
        Ok(changed > 0)
    }

    /// Delete metadata and return the opaque secret reference for keychain cleanup.
    pub fn remove_provider_connection(
        &mut self,
        connection_id: &str,
    ) -> Result<Option<CredentialRef>, FactoryCoreError> {
        let credential_ref = self
            .get_provider_connection(connection_id)?
            .map(|connection| connection.credential_ref);
        if credential_ref.is_some() {
            self.connection.execute(
                "DELETE FROM factory_provider_connections WHERE id = ?1",
                params![connection_id],
            )?;
        }
        Ok(credential_ref)
    }

    fn get_provider_connection_by_identity(
        &self,
        provider: ProviderKind,
        external_account_id: &str,
    ) -> Result<Option<ProviderConnection>, FactoryCoreError> {
        self.connection
            .query_row(
                "SELECT id, provider, external_account_id, display_name,
                        granted_scopes_json, capabilities_json, resources_json,
                        credential_ref, status, connected_at_unix,
                        last_verified_at_unix, expires_at_unix, has_refresh_token,
                        refresh_token_expires_at_unix
                 FROM factory_provider_connections
                 WHERE provider = ?1 AND external_account_id = ?2",
                params![provider.as_db_value(), external_account_id],
                connection_from_row,
            )
            .optional()
            .map_err(Into::into)
    }
}

fn validate_draft(draft: &ProviderConnectionDraft) -> Result<(), FactoryCoreError> {
    if !draft.has_refresh_token && draft.refresh_token_expires_at_unix.is_some() {
        return Err(FactoryCoreError::InvalidProviderMetadata);
    }
    validate_text(&draft.external_account_id, 1, 256)?;
    validate_text(&draft.display_name, 1, 160)?;

    if draft.granted_scopes.len() > 64 {
        return Err(FactoryCoreError::InvalidProviderMetadata);
    }
    let mut scopes = HashSet::new();
    for scope in &draft.granted_scopes {
        validate_text(scope, 1, 128)?;
        if !scopes.insert(scope) {
            return Err(FactoryCoreError::InvalidProviderMetadata);
        }
    }
    validate_selection(draft.provider, &draft.capabilities, &draft.resources)
}

fn validate_selection(
    provider: ProviderKind,
    capabilities: &[ProviderCapability],
    resources: &[ProviderResource],
) -> Result<(), FactoryCoreError> {
    if capabilities.len() > 32 || resources.len() > 500 {
        return Err(FactoryCoreError::InvalidProviderMetadata);
    }

    let mut capability_set = HashSet::new();
    for capability in capabilities {
        if capability.provider() != provider || !capability_set.insert(*capability) {
            return Err(FactoryCoreError::InvalidProviderMetadata);
        }
    }

    let mut resource_ids = HashSet::new();
    for resource in resources {
        if resource.kind.provider() != provider {
            return Err(FactoryCoreError::InvalidProviderMetadata);
        }
        validate_text(&resource.external_id, 1, 512)?;
        validate_text(&resource.display_name, 1, 160)?;
        if let Some(parent_id) = resource.parent_id.as_deref() {
            validate_text(parent_id, 1, 512)?;
        }
        if !resource_ids.insert((resource.kind, resource.external_id.as_str())) {
            return Err(FactoryCoreError::InvalidProviderMetadata);
        }
    }

    // Child resources are meaningful only while their selected parent remains
    // selected. This keeps capability/resource selection coherent after reload.
    for resource in resources {
        let required_parent = match resource.kind {
            ProviderResourceKind::GitHubRepository => {
                Some(ProviderResourceKind::GitHubInstallation)
            }
            ProviderResourceKind::CloudflareZone
            | ProviderResourceKind::CloudflarePagesProject
            | ProviderResourceKind::CloudflareWorker => {
                Some(ProviderResourceKind::CloudflareAccount)
            }
            ProviderResourceKind::GitHubInstallation | ProviderResourceKind::CloudflareAccount => {
                None
            }
        };

        match (required_parent, resource.parent_id.as_deref()) {
            (None, None) => {}
            (None, Some(_)) => return Err(FactoryCoreError::InvalidProviderMetadata),
            (Some(_), None) => return Err(FactoryCoreError::InvalidProviderMetadata),
            (Some(parent_kind), Some(parent_id)) => {
                if !resource_ids.contains(&(parent_kind, parent_id)) {
                    return Err(FactoryCoreError::InvalidProviderMetadata);
                }
            }
        }
    }
    Ok(())
}

fn validate_text(value: &str, min: usize, max: usize) -> Result<(), FactoryCoreError> {
    if value.trim().len() < min
        || value.chars().count() > max
        || value.chars().any(char::is_control)
    {
        return Err(FactoryCoreError::InvalidProviderMetadata);
    }
    Ok(())
}

fn connection_from_row(row: &Row<'_>) -> rusqlite::Result<ProviderConnection> {
    let provider_value: String = row.get(1)?;
    let status_value: String = row.get(8)?;
    let credential_ref_value: String = row.get(7)?;

    let provider =
        ProviderKind::from_db_value(&provider_value).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let status = ProviderConnectionStatus::from_db_value(&status_value)
        .map_err(|_| rusqlite::Error::InvalidQuery)?;
    let credential_ref = CredentialRef::from_stored(credential_ref_value)
        .map_err(|_| rusqlite::Error::InvalidQuery)?;

    let scopes_json: String = row.get(4)?;
    let capabilities_json: String = row.get(5)?;
    let resources_json: String = row.get(6)?;

    let granted_scopes =
        serde_json::from_str(&scopes_json).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let capabilities =
        serde_json::from_str(&capabilities_json).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let resources =
        serde_json::from_str(&resources_json).map_err(|_| rusqlite::Error::InvalidQuery)?;

    Ok(ProviderConnection {
        id: row.get(0)?,
        provider,
        external_account_id: row.get(2)?,
        display_name: row.get(3)?,
        granted_scopes,
        capabilities,
        resources,
        credential_ref,
        status,
        connected_at_unix: row.get(9)?,
        last_verified_at_unix: row.get(10)?,
        expires_at_unix: row.get(11)?,
        has_refresh_token: row.get(12)?,
        refresh_token_expires_at_unix: row.get(13)?,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        LocalStore, ProviderCapability, ProviderConnectionDraft, ProviderConnectionStatus,
        ProviderKind, ProviderResource, ProviderResourceKind,
    };
    use crate::credential_store::CredentialRef;

    fn draft(
        provider: ProviderKind,
        account_id: &str,
        resource_kind: ProviderResourceKind,
        capability: ProviderCapability,
    ) -> ProviderConnectionDraft {
        let mut resources = Vec::new();
        let parent = match resource_kind {
            ProviderResourceKind::GitHubRepository => {
                Some((ProviderResourceKind::GitHubInstallation, "installation-123"))
            }
            ProviderResourceKind::CloudflareZone => {
                Some((ProviderResourceKind::CloudflareAccount, "account-123"))
            }
            _ => None,
        };
        if let Some((kind, external_id)) = parent {
            resources.push(ProviderResource {
                kind,
                external_id: external_id.to_owned(),
                display_name: "Selected parent".to_owned(),
                parent_id: None,
            });
        }
        resources.push(ProviderResource {
            kind: resource_kind,
            external_id: "resource-123".to_owned(),
            display_name: "Selected resource".to_owned(),
            parent_id: parent.map(|(_, external_id)| external_id.to_owned()),
        });

        ProviderConnectionDraft {
            provider,
            external_account_id: account_id.to_owned(),
            display_name: "Developer Account".to_owned(),
            granted_scopes: if provider == ProviderKind::Cloudflare {
                vec!["account-settings.read".to_owned(), "zone.read".to_owned()]
            } else {
                Vec::new()
            },
            capabilities: vec![capability],
            resources,
            credential_ref: CredentialRef::generate(),
            expires_at_unix: Some(1_900_000_000),
            has_refresh_token: true,
            refresh_token_expires_at_unix: Some(2_000_000_000),
        }
    }

    #[test]
    fn provider_connection_is_pending_until_verified() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let saved = store
            .save_provider_connection(draft(
                ProviderKind::GitHub,
                "github-user-42",
                ProviderResourceKind::GitHubRepository,
                ProviderCapability::GitHubReadRepositories,
            ))
            .expect("save provider connection")
            .connection;

        assert_eq!(saved.status, ProviderConnectionStatus::PendingVerification);
        assert!(saved.last_verified_at_unix.is_none());
        assert!(
            store
                .mark_provider_connection_verified(&saved.id, 1_800_000_000, Some(1_900_000_000))
                .expect("mark verified")
        );
        let reloaded = store
            .get_provider_connection(&saved.id)
            .expect("get connection")
            .expect("connection exists");
        assert_eq!(reloaded.status, ProviderConnectionStatus::Connected);
        assert_eq!(reloaded.last_verified_at_unix, Some(1_800_000_000));
    }

    #[test]
    fn reconnecting_same_identity_rotates_credential_reference() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let first = store
            .save_provider_connection(draft(
                ProviderKind::Cloudflare,
                "cf-user-7",
                ProviderResourceKind::CloudflareZone,
                ProviderCapability::CloudflareReadZones,
            ))
            .expect("first save");
        let second = store
            .save_provider_connection(draft(
                ProviderKind::Cloudflare,
                "cf-user-7",
                ProviderResourceKind::CloudflareZone,
                ProviderCapability::CloudflareReadZones,
            ))
            .expect("reconnect");

        assert_eq!(first.connection.id, second.connection.id);
        assert_ne!(
            first.connection.credential_ref.as_str(),
            second.connection.credential_ref.as_str()
        );
        assert_eq!(
            second.replaced_credential_ref,
            Some(first.connection.credential_ref.clone())
        );
        assert_eq!(store.list_provider_connections().expect("list").len(), 1);
    }

    #[test]
    fn expired_access_token_remains_connected_when_refresh_token_is_valid() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let saved = store
            .save_provider_connection(draft(
                ProviderKind::Cloudflare,
                "cf-user-8",
                ProviderResourceKind::CloudflareZone,
                ProviderCapability::CloudflareReadZones,
            ))
            .expect("save")
            .connection;
        store
            .mark_provider_connection_verified(&saved.id, 1_800_000_000, Some(1_900_000_000))
            .expect("verify");

        assert_eq!(
            store
                .mark_expired_provider_connections_needs_attention(1_900_000_000)
                .expect("refresh remains available"),
            0
        );
        assert_eq!(
            store
                .get_provider_connection(&saved.id)
                .expect("get")
                .expect("record")
                .status,
            ProviderConnectionStatus::Connected
        );
    }

    #[test]
    fn expired_refresh_token_requires_user_attention() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let mut connection_draft = draft(
            ProviderKind::Cloudflare,
            "cf-user-9",
            ProviderResourceKind::CloudflareZone,
            ProviderCapability::CloudflareReadZones,
        );
        connection_draft.refresh_token_expires_at_unix = Some(1_900_000_000);
        let saved = store
            .save_provider_connection(connection_draft)
            .expect("save")
            .connection;

        assert_eq!(
            store
                .mark_expired_provider_connections_needs_attention(1_900_000_000)
                .expect("refresh expired"),
            1
        );
        assert_eq!(
            store
                .get_provider_connection(&saved.id)
                .expect("get")
                .expect("record")
                .status,
            ProviderConnectionStatus::NeedsAttention
        );
    }

    #[test]
    fn credential_rotation_returns_old_reference_and_requires_reverification() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let original = store
            .save_provider_connection(draft(
                ProviderKind::GitHub,
                "github-user-88",
                ProviderResourceKind::GitHubRepository,
                ProviderCapability::GitHubReadRepositories,
            ))
            .expect("save")
            .connection;
        store
            .mark_provider_connection_verified(&original.id, 1_800_000_000, Some(1_900_000_000))
            .expect("verify original");
        let new_reference = CredentialRef::generate();

        let old = store
            .rotate_provider_credential(
                &original.id,
                new_reference.clone(),
                Some(1_850_000_000),
                true,
                Some(1_950_000_000),
            )
            .expect("rotate")
            .expect("connection existed");
        assert_eq!(old, *original.credential_reference());
        let reloaded = store
            .get_provider_connection(&original.id)
            .expect("get")
            .expect("record");
        assert_eq!(reloaded.credential_reference(), &new_reference);
        assert_eq!(
            reloaded.status,
            ProviderConnectionStatus::PendingVerification
        );
        assert!(reloaded.last_verified_at_unix.is_none());
    }

    #[test]
    fn refreshed_token_lifetime_updates_access_and_refresh_expiry() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let saved = store
            .save_provider_connection(draft(
                ProviderKind::GitHub,
                "github-user-77",
                ProviderResourceKind::GitHubRepository,
                ProviderCapability::GitHubReadRepositories,
            ))
            .expect("save")
            .connection;

        assert!(
            store
                .update_provider_token_lifetime(
                    &saved.id,
                    Some(1_850_000_000),
                    true,
                    Some(1_950_000_000),
                )
                .expect("update token lifetime")
        );
        let reloaded = store
            .get_provider_connection(&saved.id)
            .expect("get")
            .expect("record");
        assert_eq!(reloaded.expires_at_unix, Some(1_850_000_000));
        assert!(reloaded.has_refresh_token);
        assert_eq!(reloaded.refresh_token_expires_at_unix, Some(1_950_000_000));
    }

    #[test]
    fn rejects_child_resources_without_a_selected_parent() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let invalid = ProviderConnectionDraft {
            provider: ProviderKind::GitHub,
            external_account_id: "github-user-101".to_owned(),
            display_name: "Developer Account".to_owned(),
            granted_scopes: Vec::new(),
            capabilities: vec![ProviderCapability::GitHubReadRepositories],
            resources: vec![ProviderResource {
                kind: ProviderResourceKind::GitHubRepository,
                external_id: "repo-123".to_owned(),
                display_name: "org/repo".to_owned(),
                parent_id: Some("installation-456".to_owned()),
            }],
            credential_ref: CredentialRef::generate(),
            expires_at_unix: Some(1_900_000_000),
            has_refresh_token: true,
            refresh_token_expires_at_unix: Some(2_000_000_000),
        };

        assert!(store.save_provider_connection(invalid).is_err());
        assert!(store.list_provider_connections().expect("list").is_empty());
    }

    #[test]
    fn rejects_cross_provider_capabilities_and_resources() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let invalid = draft(
            ProviderKind::GitHub,
            "github-user-42",
            ProviderResourceKind::CloudflareZone,
            ProviderCapability::CloudflareReadZones,
        );

        assert!(store.save_provider_connection(invalid).is_err());
        assert!(store.list_provider_connections().expect("list").is_empty());
    }

    #[test]
    fn removal_returns_opaque_keychain_reference() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let mut store =
            LocalStore::open(temp.path().join("factory.sqlite3")).expect("open local store");
        let saved = store
            .save_provider_connection(draft(
                ProviderKind::GitHub,
                "github-user-42",
                ProviderResourceKind::GitHubRepository,
                ProviderCapability::GitHubReadRepositories,
            ))
            .expect("save")
            .connection;
        let reference = store
            .remove_provider_connection(&saved.id)
            .expect("remove")
            .expect("credential ref");

        assert_eq!(reference, saved.credential_ref);
        assert!(
            store
                .get_provider_connection(&saved.id)
                .expect("get")
                .is_none()
        );
    }
}
