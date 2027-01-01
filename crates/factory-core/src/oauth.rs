use std::fmt;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;
use zeroize::Zeroize;

const MIN_TRANSACTION_TTL_SECONDS: i64 = 30;
const MAX_TRANSACTION_TTL_SECONDS: i64 = 900;

/// One short-lived OAuth authorization transaction for a public client.
///
/// State and the PKCE verifier are in-memory secrets: callers must not persist
/// them in SQLite, browser storage, URLs, telemetry, or logs.
pub struct OAuthTransaction {
    state: String,
    code_verifier: String,
    code_challenge: String,
    expires_at_unix: i64,
}

impl OAuthTransaction {
    /// Generate independent 256-bit state and PKCE verifier values.
    pub fn new_pkce(
        now_unix: i64,
        ttl_seconds: i64,
    ) -> Result<Self, OAuthTransactionError> {
        if !(MIN_TRANSACTION_TTL_SECONDS..=MAX_TRANSACTION_TTL_SECONDS)
            .contains(&ttl_seconds)
        {
            return Err(OAuthTransactionError::InvalidLifetime);
        }
        let expires_at_unix = now_unix
            .checked_add(ttl_seconds)
            .ok_or(OAuthTransactionError::InvalidLifetime)?;

        let mut entropy = [0_u8; 64];
        let mut rng = OsRng;
        rng.try_fill_bytes(&mut entropy)
            .map_err(|_| OAuthTransactionError::RandomnessUnavailable)?;

        let state = URL_SAFE_NO_PAD.encode(&entropy[..32]);
        let code_verifier = URL_SAFE_NO_PAD.encode(&entropy[32..]);
        entropy.zeroize();

        let code_challenge = challenge_for_verifier(&code_verifier);
        Ok(Self {
            state,
            code_verifier,
            code_challenge,
            expires_at_unix,
        })
    }

    /// The state value to bind to the authorization request.
    pub fn state(&self) -> &str {
        &self.state
    }

    /// The S256 challenge to send to the authorization server.
    pub fn code_challenge(&self) -> &str {
        &self.code_challenge
    }

    /// The verifier to send only to the token endpoint during code exchange.
    pub fn code_verifier(&self) -> &str {
        &self.code_verifier
    }

    pub fn expires_at_unix(&self) -> i64 {
        self.expires_at_unix
    }

    /// Reject expired callbacks and compare state values in constant time.
    pub fn validate_callback(
        &self,
        received_state: &str,
        now_unix: i64,
    ) -> Result<(), OAuthTransactionError> {
        if now_unix >= self.expires_at_unix {
            return Err(OAuthTransactionError::Expired);
        }
        if !bool::from(self.state.as_bytes().ct_eq(received_state.as_bytes())) {
            return Err(OAuthTransactionError::StateMismatch);
        }
        Ok(())
    }
}

impl fmt::Debug for OAuthTransaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OAuthTransaction")
            .field("state", &"[redacted]")
            .field("code_verifier", &"[redacted]")
            .field("code_challenge", &self.code_challenge)
            .field("expires_at_unix", &self.expires_at_unix)
            .finish()
    }
}

impl Drop for OAuthTransaction {
    fn drop(&mut self) {
        self.state.zeroize();
        self.code_verifier.zeroize();
    }
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum OAuthTransactionError {
    #[error("OAuth transaction lifetime must be between 30 and 900 seconds")]
    InvalidLifetime,
    #[error("operating-system cryptographic randomness is unavailable")]
    RandomnessUnavailable,
    #[error("OAuth authorization transaction has expired")]
    Expired,
    #[error("OAuth callback state does not match the active transaction")]
    StateMismatch,
}

fn challenge_for_verifier(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::{
        OAuthTransaction, OAuthTransactionError, challenge_for_verifier,
    };

    #[test]
    fn generates_pkce_s256_challenge() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            challenge_for_verifier(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn accepts_matching_state_before_expiry() {
        let transaction = OAuthTransaction::new_pkce(1_800_000_000, 300)
            .expect("create OAuth transaction");
        assert_eq!(transaction.code_challenge().len(), 43);
        assert_eq!(transaction.code_verifier().len(), 43);
        assert_eq!(transaction.state().len(), 43);
        assert_eq!(
            transaction.validate_callback(transaction.state(), 1_800_000_001),
            Ok(())
        );
    }

    #[test]
    fn rejects_mismatched_and_expired_callbacks() {
        let transaction =
            OAuthTransaction::new_pkce(1_800_000_000, 300).expect("create transaction");
        assert_eq!(
            transaction.validate_callback("attacker-state", 1_800_000_001),
            Err(OAuthTransactionError::StateMismatch)
        );
        assert_eq!(
            transaction.validate_callback(transaction.state(), 1_800_000_300),
            Err(OAuthTransactionError::Expired)
        );
    }

    #[test]
    fn rejects_unreasonable_lifetimes_and_integer_overflow() {
        assert_eq!(
            OAuthTransaction::new_pkce(1_800_000_000, 10).err(),
            Some(OAuthTransactionError::InvalidLifetime)
        );
        assert_eq!(
            OAuthTransaction::new_pkce(i64::MAX - 10, 300).err(),
            Some(OAuthTransactionError::InvalidLifetime)
        );
    }

    #[test]
    fn debug_output_does_not_expose_state_or_verifier() {
        let transaction =
            OAuthTransaction::new_pkce(1_800_000_000, 300).expect("create transaction");
        let debug = format!("{transaction:?}");
        assert!(!debug.contains(transaction.state()));
        assert!(!debug.contains(transaction.code_verifier()));
        assert!(debug.contains("[redacted]"));
    }
}
