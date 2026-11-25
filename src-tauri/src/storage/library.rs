use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::OptionalExtension;
use serde::{de::DeserializeOwned, Serialize};

use crate::domain::{model::LibrarySnapshot, AppError, AppErrorKind, MusicSource};

use super::{Database, StorageError};

#[derive(Clone)]
pub struct LibraryStore {
    database: Arc<Database>,
}

impl LibraryStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn save<T: Serialize>(
        &self,
        source: MusicSource,
        account_id: &str,
        kind: &str,
        page: u32,
        limit: u32,
        data: &T,
    ) -> Result<u64, AppError> {
        let payload = serde_json::to_string(data)
            .map_err(|_| storage_protocol_error("library_snapshot_serialize_failed"))?;
        let synced_at_ms = now_ms();
        let synced_at_value = i64::try_from(synced_at_ms)
            .map_err(|_| storage_protocol_error("library_snapshot_timestamp_overflow"))?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection
            .transaction()
            .map_err(|error| storage_error(error.into()))?;
        transaction
            .execute(
                "INSERT INTO library_snapshots
                 (source, account_id, kind, page, page_limit, payload_json, synced_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(source, account_id, kind, page, page_limit) DO UPDATE SET
                    payload_json = excluded.payload_json,
                    synced_at_ms = excluded.synced_at_ms",
                (
                    source.to_string(),
                    account_id,
                    kind,
                    page,
                    limit,
                    payload,
                    synced_at_value,
                ),
            )
            .map_err(|error| storage_error(error.into()))?;
        transaction
            .commit()
            .map_err(|error| storage_error(error.into()))?;
        Ok(synced_at_ms)
    }

    pub fn load<T: DeserializeOwned>(
        &self,
        source: MusicSource,
        account_id: &str,
        kind: &str,
        page: u32,
        limit: u32,
    ) -> Result<Option<LibrarySnapshot<T>>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let row = connection
            .query_row(
                "SELECT payload_json, synced_at_ms FROM library_snapshots
                 WHERE source = ?1 AND account_id = ?2 AND kind = ?3
                    AND page = ?4 AND page_limit = ?5",
                (source.to_string(), account_id, kind, page, limit),
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()
            .map_err(|error| storage_error(error.into()))?;
        let Some((payload, synced_at_ms)) = row else {
            return Ok(None);
        };
        let data = serde_json::from_str(&payload)
            .map_err(|_| storage_protocol_error("library_snapshot_corrupt"))?;
        let synced_at_ms = u64::try_from(synced_at_ms)
            .map_err(|_| storage_protocol_error("library_snapshot_corrupt"))?;
        Ok(Some(LibrarySnapshot {
            data,
            synced_at_ms,
            stale: true,
            warning: None,
        }))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn storage_error(error: StorageError) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        "library_storage_failed",
        error.to_string(),
    )
}

fn storage_protocol_error(code: &str) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        code,
        "stored user library data is invalid",
    )
}

#[cfg(test)]
mod tests {
    use crate::domain::{model::UserProfile, SourceId};

    use super::*;

    fn profile(name: &str) -> UserProfile {
        UserProfile {
            id: SourceId::new(MusicSource::Netease, "123").expect("user ID"),
            nickname: name.to_string(),
            avatar_url: None,
            signature: None,
            level: None,
            listen_songs: None,
            following_count: None,
            follower_count: None,
            playlist_count: None,
            vip_type: None,
            vip_level: None,
            vip_experience: None,
        }
    }

    #[test]
    fn mirrors_are_scoped_to_account_and_page() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = LibraryStore::new(database);
        store
            .save(
                MusicSource::Netease,
                "123",
                "profile",
                0,
                0,
                &profile("First"),
            )
            .expect("save first mirror");
        store
            .save(
                MusicSource::Netease,
                "456",
                "profile",
                0,
                0,
                &profile("Second"),
            )
            .expect("save second mirror");

        let first = store
            .load::<UserProfile>(MusicSource::Netease, "123", "profile", 0, 0)
            .expect("load first mirror")
            .expect("first mirror exists");
        assert_eq!(first.data.nickname, "First");
        assert!(first.stale);
        let second = store
            .load::<UserProfile>(MusicSource::Netease, "456", "profile", 0, 0)
            .expect("load second mirror")
            .expect("second mirror exists");
        assert_eq!(second.data.nickname, "Second");
        assert!(store
            .load::<UserProfile>(MusicSource::Netease, "789", "profile", 0, 0)
            .expect("load missing mirror")
            .is_none());
    }

    #[test]
    fn saving_replaces_only_the_same_snapshot() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = LibraryStore::new(database);
        for name in ["Before", "After"] {
            store
                .save(MusicSource::Netease, "123", "profile", 0, 0, &profile(name))
                .expect("save mirror");
        }
        let snapshot = store
            .load::<UserProfile>(MusicSource::Netease, "123", "profile", 0, 0)
            .expect("load mirror")
            .expect("mirror exists");
        assert_eq!(snapshot.data.nickname, "After");
    }
}
