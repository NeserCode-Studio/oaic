use std::{collections::BTreeMap, fmt, io, path::PathBuf};

use serde::{Deserialize, Serialize};

use super::vault::{SecretBytes, SessionVault};

const SESSION_SCHEMA_VERSION: u32 = 1;
const MAX_FIELDS: usize = 64;
const MAX_FIELD_BYTES: usize = 256 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountSession {
    schema_version: u32,
    provider: String,
    saved_at_ms: u64,
    expires_at_ms: Option<u64>,
    fields: BTreeMap<String, String>,
}

impl AccountSession {
    pub fn new(
        provider: impl Into<String>,
        saved_at_ms: u64,
        expires_at_ms: Option<u64>,
    ) -> io::Result<Self> {
        let session = Self {
            schema_version: SESSION_SCHEMA_VERSION,
            provider: provider.into(),
            saved_at_ms,
            expires_at_ms,
            fields: BTreeMap::new(),
        };
        session.validate_metadata()?;
        Ok(session)
    }

    pub fn insert(&mut self, name: &str, value: impl Into<String>) -> io::Result<()> {
        if !valid_field_name(name) {
            return Err(invalid_input("session field name is invalid"));
        }
        let value = value.into();
        if value.is_empty() {
            return Err(invalid_input("session field value is empty"));
        }
        let next_count = self.fields.len() + usize::from(!self.fields.contains_key(name));
        if next_count > MAX_FIELDS {
            return Err(invalid_input("session field count is invalid"));
        }
        let replaced_bytes = self
            .fields
            .get(name)
            .map_or(0, |previous| name.len() + previous.len());
        let next_bytes = self
            .field_bytes()?
            .checked_sub(replaced_bytes)
            .and_then(|size| size.checked_add(name.len()))
            .and_then(|size| size.checked_add(value.len()))
            .ok_or_else(|| invalid_input("session size overflow"))?;
        if next_bytes > MAX_FIELD_BYTES {
            return Err(invalid_input("session exceeds the size limit"));
        }
        if let Some(mut previous) = self.fields.insert(name.to_string(), value) {
            // SAFETY: the replaced String owns this buffer and is dropped immediately.
            super::wipe(unsafe { previous.as_bytes_mut() });
        }
        Ok(())
    }

    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }

    pub fn expires_at_ms(&self) -> Option<u64> {
        self.expires_at_ms
    }

    fn validate(&self) -> io::Result<()> {
        self.validate_metadata()?;
        if self.fields.is_empty() || self.fields.len() > MAX_FIELDS {
            return Err(invalid_input("session field count is invalid"));
        }
        if self.field_bytes()? > MAX_FIELD_BYTES {
            return Err(invalid_input("session exceeds the size limit"));
        }
        Ok(())
    }

    fn validate_metadata(&self) -> io::Result<()> {
        if self.schema_version != SESSION_SCHEMA_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported account session schema",
            ));
        }
        if !valid_provider(&self.provider) || self.saved_at_ms == 0 {
            return Err(invalid_input("session provider or timestamp is invalid"));
        }
        if self.expires_at_ms == Some(0) {
            return Err(invalid_input("session expiry is invalid"));
        }
        Ok(())
    }

    fn field_bytes(&self) -> io::Result<usize> {
        self.fields
            .iter()
            .try_fold(0_usize, |total, (name, value)| {
                if !valid_field_name(name) || value.is_empty() {
                    return Err(invalid_input("session field is invalid"));
                }
                total
                    .checked_add(name.len())
                    .and_then(|size| size.checked_add(value.len()))
                    .ok_or_else(|| invalid_input("session size overflow"))
            })
    }
}

impl fmt::Debug for AccountSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountSession")
            .field("schema_version", &self.schema_version)
            .field("provider", &self.provider)
            .field("saved_at_ms", &self.saved_at_ms)
            .field("expires_at_ms", &self.expires_at_ms)
            .field("fields", &self.fields.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Drop for AccountSession {
    fn drop(&mut self) {
        for value in self.fields.values_mut() {
            // SAFETY: the String owns this buffer and no references are used afterwards.
            super::wipe(unsafe { value.as_bytes_mut() });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalSessionState {
    NotStored,
    Stored,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalSessionStatus {
    pub provider: String,
    pub state: LocalSessionState,
    pub saved_at_ms: Option<u64>,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct AccountSessionStore {
    vault: SessionVault,
}

impl AccountSessionStore {
    pub fn new(root: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            vault: SessionVault::new(root)?,
        })
    }

    #[cfg(windows)]
    pub fn save(&self, session: &AccountSession) -> io::Result<()> {
        session.validate()?;
        let serialized = SecretBytes::new(serde_json::to_vec(session).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("serialize session: {error}"),
            )
        })?);
        self.vault.save(&session.provider, serialized.as_slice())
    }

    #[cfg(windows)]
    pub fn load(&self, provider: &str) -> io::Result<Option<AccountSession>> {
        let Some(serialized) = self.vault.load(provider)? else {
            return Ok(None);
        };
        let session: AccountSession = serde_json::from_slice(serialized.as_slice())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        session.validate()?;
        if session.provider != provider {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "session provider does not match its vault entry",
            ));
        }
        Ok(Some(session))
    }

    #[cfg(windows)]
    pub fn status(&self, provider: &str, now_ms: u64) -> io::Result<LocalSessionStatus> {
        let Some(session) = self.load(provider)? else {
            return Ok(LocalSessionStatus {
                provider: provider.to_string(),
                state: LocalSessionState::NotStored,
                saved_at_ms: None,
                expires_at_ms: None,
            });
        };
        let state = if session
            .expires_at_ms
            .is_some_and(|expires_at_ms| expires_at_ms <= now_ms)
        {
            LocalSessionState::Expired
        } else {
            LocalSessionState::Stored
        };
        Ok(LocalSessionStatus {
            provider: provider.to_string(),
            state,
            saved_at_ms: Some(session.saved_at_ms),
            expires_at_ms: session.expires_at_ms,
        })
    }

    pub fn logout(&self, provider: &str) -> io::Result<bool> {
        self.vault.remove(provider)
    }
}

fn valid_provider(provider: &str) -> bool {
    !provider.is_empty()
        && provider.len() <= 64
        && provider
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

fn valid_field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

fn invalid_input(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use std::{fs, process};

    use super::*;

    fn synthetic_session(expires_at_ms: Option<u64>) -> AccountSession {
        let mut session = AccountSession::new("qq", 1_000, expires_at_ms).expect("new session");
        session
            .insert("musickey", "synthetic-music-key")
            .expect("insert key");
        session
            .insert("musicid", "123456")
            .expect("insert account id");
        session
    }

    #[cfg(windows)]
    #[test]
    fn store_roundtrip_expiry_and_logout() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent")
            .join("tmp")
            .join("session-store-tests")
            .join(process::id().to_string());
        let _ = fs::remove_dir_all(&root);
        let store = AccountSessionStore::new(&root).expect("create store");
        assert_eq!(
            store.status("qq", 1_500).expect("empty status").state,
            LocalSessionState::NotStored
        );

        store
            .save(&synthetic_session(Some(2_000)))
            .expect("save session");
        let status = store.status("qq", 1_500).expect("stored status");
        assert_eq!(status.state, LocalSessionState::Stored);
        assert_eq!(status.expires_at_ms, Some(2_000));
        assert_eq!(
            store.status("qq", 2_000).expect("expired status").state,
            LocalSessionState::Expired
        );
        let loaded = store.load("qq").expect("load").expect("session");
        assert_eq!(loaded.field("musickey"), Some("synthetic-music-key"));
        assert!(!format!("{loaded:?}").contains("synthetic-music-key"));
        assert!(store.logout("qq").expect("logout"));
        assert!(!store.logout("qq").expect("second logout"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_invalid_fields_and_redacts_debug() {
        assert!(AccountSession::new("../escape", 1_000, None).is_err());
        assert!(AccountSession::new("qq", 0, None).is_err());
        let mut session = AccountSession::new("qq", 1_000, None).expect("new session");
        assert!(session.insert("../escape", "synthetic").is_err());
        assert!(session.insert("token", "").is_err());
        session.insert("token", "synthetic").expect("insert token");
        let debug = format!("{session:?}");
        assert!(debug.contains("token"));
        assert!(!debug.contains("synthetic"));
    }

    #[cfg(windows)]
    #[test]
    fn rejects_unknown_schema_and_provider_mismatch() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent")
            .join("tmp")
            .join("session-schema-tests")
            .join(process::id().to_string());
        let _ = fs::remove_dir_all(&root);
        let vault = SessionVault::new(&root).expect("create vault");
        let store = AccountSessionStore::new(&root).expect("create store");
        let mut session = synthetic_session(None);
        session.schema_version += 1;
        vault
            .save(
                "qq",
                &serde_json::to_vec(&session).expect("serialize unknown schema"),
            )
            .expect("save synthetic unknown schema");
        assert!(store.load("qq").is_err());

        session.schema_version = SESSION_SCHEMA_VERSION;
        session.provider = "netease".to_string();
        vault
            .save(
                "qq",
                &serde_json::to_vec(&session).expect("serialize provider mismatch"),
            )
            .expect("save synthetic provider mismatch");
        assert!(store.load("qq").is_err());
        let _ = fs::remove_dir_all(root);
    }
}
