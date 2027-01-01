use std::fmt;

use keyring::Entry;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroize;

const KEYRING_SERVICE: &str = "ir.chetap.software-factory";

/// Opaque pointer to a secret held by the operating system credential manager.
///
/// The identifier is safe to persist in SQLite. It is not the credential itself.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CredentialRef(String);

impl CredentialRef {
    pub(crate) fn generate() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub(crate) fn from_stored(value: String) -> Result<Self, CredentialStoreError> {
        Uuid::parse_str(&value)
            .map_err(|_| CredentialStoreError::InvalidReference)?;
        Ok(Self(value))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CredentialRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CredentialRef([redacted])")
    }
}

#[derive(Debug, Error)]
pub enum CredentialStoreError {
    #[error("operating-system credential store failed: {0}")]
    Backend(String),
    #[error("stored credential reference is invalid")]
    InvalidReference,
    #[error("credential payload could not be encoded: {0}")]
    Serialization(String),
}

/// The Core depends on this narrow interface, not on a particular OS keychain.
pub trait CredentialStore: Send + Sync {
    fn store_secret(&self, secret: &[u8]) -> Result<CredentialRef, CredentialStoreError>;
    fn read_secret(&self, reference: &CredentialRef) -> Result<Vec<u8>, CredentialStoreError>;
    fn delete_secret(&self, reference: &CredentialRef) -> Result<(), CredentialStoreError>;
}

/// Uses Keychain on macOS, Credential Manager on Windows, and Secret Service on Linux.
///
/// There is intentionally no plaintext-file fallback. When the OS credential service
/// is unavailable, connecting a provider fails closed instead of weakening storage.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemCredentialStore;

impl SystemCredentialStore {
    fn entry(reference: &CredentialRef) -> Result<Entry, CredentialStoreError> {
        Entry::new(KEYRING_SERVICE, reference.as_str())
            .map_err(|error| CredentialStoreError::Backend(error.to_string()))
    }
}

impl CredentialStore for SystemCredentialStore {
    fn store_secret(&self, secret: &[u8]) -> Result<CredentialRef, CredentialStoreError> {
        let reference = CredentialRef::generate();
        Self::entry(&reference)?
            .set_secret(secret)
            .map_err(|error| CredentialStoreError::Backend(error.to_string()))?;
        Ok(reference)
    }

    fn read_secret(&self, reference: &CredentialRef) -> Result<Vec<u8>, CredentialStoreError> {
        Self::entry(reference)?
            .get_secret()
            .map_err(|error| CredentialStoreError::Backend(error.to_string()))
    }

    fn delete_secret(&self, reference: &CredentialRef) -> Result<(), CredentialStoreError> {
        Self::entry(reference)?
            .delete_credential()
            .map_err(|error| CredentialStoreError::Backend(error.to_string()))
    }
}

/// OAuth token material. Never persist this structure in SQLite or serialize it into logs.
#[derive(Serialize, Deserialize)]
pub struct ProviderTokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: String,
    pub expires_at_unix: Option<i64>,
    pub refresh_token_expires_at_unix: Option<i64>,
}

impl ProviderTokenSet {
    pub fn persist(
        &self,
        store: &impl CredentialStore,
    ) -> Result<CredentialRef, CredentialStoreError> {
        if self.access_token.is_empty() || self.token_type.is_empty() {
            return Err(CredentialStoreError::Serialization(
                "access token and token type must not be empty".to_owned(),
            ));
        }

        let mut payload = serde_json::to_vec(self)
            .map_err(|error| CredentialStoreError::Serialization(error.to_string()))?;
        let result = store.store_secret(&payload);
        payload.zeroize();
        result
    }

    pub fn restore(
        store: &impl CredentialStore,
        reference: &CredentialRef,
    ) -> Result<Self, CredentialStoreError> {
        let mut payload = store.read_secret(reference)?;
        let result = serde_json::from_slice(&payload)
            .map_err(|error| CredentialStoreError::Serialization(error.to_string()));
        payload.zeroize();
        result
    }
}

impl Drop for ProviderTokenSet {
    fn drop(&mut self) {
        self.access_token.zeroize();
        if let Some(refresh_token) = self.refresh_token.as_mut() {
            refresh_token.zeroize();
        }
        self.token_type.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::{CredentialRef, CredentialStore, CredentialStoreError, ProviderTokenSet};
    use std::{collections::HashMap, sync::Mutex};

    #[derive(Default)]
    struct MemoryCredentialStore(Mutex<HashMap<String, Vec<u8>>>);

    impl CredentialStore for MemoryCredentialStore {
        fn store_secret(&self, secret: &[u8]) -> Result<CredentialRef, CredentialStoreError> {
            let reference = CredentialRef::generate();
            self.0
                .lock()
                .expect("memory store lock")
                .insert(reference.as_str().to_owned(), secret.to_vec());
            Ok(reference)
        }

        fn read_secret(&self, reference: &CredentialRef) -> Result<Vec<u8>, CredentialStoreError> {
            self.0
                .lock()
                .expect("memory store lock")
                .get(reference.as_str())
                .cloned()
                .ok_or_else(|| CredentialStoreError::Backend("not found".to_owned()))
        }

        fn delete_secret(&self, reference: &CredentialRef) -> Result<(), CredentialStoreError> {
            self.0
                .lock()
                .expect("memory store lock")
                .remove(reference.as_str());
            Ok(())
        }
    }

    #[test]
    fn token_material_round_trips_without_exposing_it_in_reference_debug() {
        let store = MemoryCredentialStore::default();
        let tokens = ProviderTokenSet {
            access_token: "access-secret".to_owned(),
            refresh_token: Some("refresh-secret".to_owned()),
            token_type: "Bearer".to_owned(),
            expires_at_unix: Some(1_900_000_000),
            refresh_token_expires_at_unix: Some(2_000_000_000),
        };

        let reference = tokens.persist(&store).expect("persist tokens");
        let restored = ProviderTokenSet::restore(&store, &reference).expect("restore tokens");

        assert_eq!(restored.access_token, "access-secret");
        assert_eq!(restored.refresh_token.as_deref(), Some("refresh-secret"));
        assert_eq!(restored.expires_at_unix, Some(1_900_000_000));
        assert_eq!(restored.refresh_token_expires_at_unix, Some(2_000_000_000));
        assert!(!format!("{reference:?}").contains("access-secret"));
        assert!(!format!("{reference:?}").contains("refresh-secret"));
    }

    #[test]
    fn invalid_stored_references_are_rejected() {
        assert!(CredentialRef::from_stored("not-a-uuid".to_owned()).is_err());
    }
}
