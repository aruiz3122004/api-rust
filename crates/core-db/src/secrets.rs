use std::collections::HashMap;
use std::sync::RwLock;
use thiserror::Error;

pub const KEYRING_SERVICE_NAME: &str = "com.apirust.client";

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("keyring error: {0}")]
    Keyring(String),
    #[error("secret not found for reference: {0}")]
    NotFound(String),
}

/// Abstraction over OS credential managers (Windows Credential Manager, macOS Keychain,
/// Linux Secret Service) so secrets are never stored in plaintext inside SQLite.
pub trait SecretStore: Send + Sync {
    fn set_secret(&self, secret_ref: &str, value: &str) -> Result<(), SecretError>;
    fn get_secret(&self, secret_ref: &str) -> Result<String, SecretError>;
    fn delete_secret(&self, secret_ref: &str) -> Result<(), SecretError>;
}

/// Native OS Keyring store backed by `keyring-rs`.
#[derive(Debug, Clone)]
pub struct OsKeyringStore {
    service: String,
}

impl Default for OsKeyringStore {
    fn default() -> Self {
        Self::new(KEYRING_SERVICE_NAME)
    }
}

impl OsKeyringStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

impl SecretStore for OsKeyringStore {
    fn set_secret(&self, secret_ref: &str, value: &str) -> Result<(), SecretError> {
        let entry = keyring::Entry::new(&self.service, secret_ref)
            .map_err(|e| SecretError::Keyring(e.to_string()))?;
        entry
            .set_password(value)
            .map_err(|e| SecretError::Keyring(e.to_string()))
    }

    fn get_secret(&self, secret_ref: &str) -> Result<String, SecretError> {
        let entry = keyring::Entry::new(&self.service, secret_ref)
            .map_err(|e| SecretError::Keyring(e.to_string()))?;
        match entry.get_password() {
            Ok(secret) => Ok(secret),
            Err(keyring::Error::NoEntry) => Err(SecretError::NotFound(secret_ref.to_string())),
            Err(e) => Err(SecretError::Keyring(e.to_string())),
        }
    }

    fn delete_secret(&self, secret_ref: &str) -> Result<(), SecretError> {
        let entry = keyring::Entry::new(&self.service, secret_ref)
            .map_err(|e| SecretError::Keyring(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(SecretError::Keyring(e.to_string())),
        }
    }
}

/// Ephemeral in-memory secret store for automated tests and headless environments.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    map: RwLock<HashMap<String, String>>,
}

impl InMemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for InMemorySecretStore {
    fn set_secret(&self, secret_ref: &str, value: &str) -> Result<(), SecretError> {
        let mut guard = self
            .map
            .write()
            .map_err(|e| SecretError::Keyring(e.to_string()))?;
        guard.insert(secret_ref.to_string(), value.to_string());
        Ok(())
    }

    fn get_secret(&self, secret_ref: &str) -> Result<String, SecretError> {
        let guard = self
            .map
            .read()
            .map_err(|e| SecretError::Keyring(e.to_string()))?;
        guard
            .get(secret_ref)
            .cloned()
            .ok_or_else(|| SecretError::NotFound(secret_ref.to_string()))
    }

    fn delete_secret(&self, secret_ref: &str) -> Result<(), SecretError> {
        let mut guard = self
            .map
            .write()
            .map_err(|e| SecretError::Keyring(e.to_string()))?;
        guard.remove(secret_ref);
        Ok(())
    }
}
