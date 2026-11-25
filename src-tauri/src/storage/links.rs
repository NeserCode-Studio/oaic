use std::{
    str::FromStr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::domain::{
    model::{MatchMethod, SourceTrackLink},
    AppError, AppErrorKind, MusicSource, SourceTrackId,
};

use super::{Database, StorageError};

#[derive(Clone)]
pub struct SourceTrackLinkStore {
    database: Arc<Database>,
}

impl SourceTrackLinkStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn list_for(&self, id: &SourceTrackId) -> Result<Vec<SourceTrackLink>, AppError> {
        let id = validate_id(id)?;
        let connection = self.database.lock().map_err(storage_error)?;
        let mut statement = connection
            .prepare(
                "SELECT left_source, left_native_id, right_source, right_native_id,
                        confidence, method, user_confirmed, created_at_ms
                 FROM source_track_links
                 WHERE (left_source = ?1 AND left_native_id = ?2)
                    OR (right_source = ?1 AND right_native_id = ?2)
                 ORDER BY created_at_ms DESC, left_native_id, right_native_id",
            )
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map((id.source.as_str(), &id.native_id), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, f32>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                ))
            })
            .map_err(sqlite_error)?;
        let mut links = Vec::new();
        for row in rows {
            let (
                left_source,
                left_id,
                right_source,
                right_id,
                confidence,
                method,
                user_confirmed,
                created_at_ms,
            ) = row.map_err(sqlite_error)?;
            let left = stored_id(&left_source, left_id)?;
            let right = stored_id(&right_source, right_id)?;
            let method = parse_method(&method)?;
            let created_at_ms = u64::try_from(created_at_ms).map_err(|_| {
                corrupt_link("a saved source track link has an invalid creation time")
            })?;
            let link = SourceTrackLink::new(
                left,
                right,
                method,
                confidence,
                user_confirmed != 0,
                created_at_ms,
            )
            .map_err(|_| corrupt_link("a saved source track link is invalid"))?;
            links.push(link);
        }
        Ok(links)
    }

    pub fn confirm(
        &self,
        left: &SourceTrackId,
        right: &SourceTrackId,
        confidence: f32,
    ) -> Result<SourceTrackLink, AppError> {
        let (left, right) = canonical_pair(validate_id(left)?, validate_id(right)?);
        let link =
            SourceTrackLink::new(left, right, MatchMethod::Manual, confidence, true, now_ms())
                .map_err(|message| invalid_link(&message))?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        transaction
            .execute(
                "INSERT INTO source_track_links
                 (left_source, left_native_id, right_source, right_native_id,
                  confidence, method, user_confirmed, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'manual', 1, ?6)
                 ON CONFLICT (
                    left_source, left_native_id, right_source, right_native_id
                 ) DO UPDATE SET
                    confidence = excluded.confidence,
                    method = excluded.method,
                    user_confirmed = excluded.user_confirmed,
                    created_at_ms = excluded.created_at_ms",
                (
                    link.left.source.as_str(),
                    &link.left.native_id,
                    link.right.source.as_str(),
                    &link.right.native_id,
                    link.confidence,
                    i64::try_from(link.created_at_ms).unwrap_or(i64::MAX),
                ),
            )
            .map_err(sqlite_error)?;
        transaction.commit().map_err(sqlite_error)?;
        Ok(link)
    }

    pub fn remove(&self, left: &SourceTrackId, right: &SourceTrackId) -> Result<(), AppError> {
        let (left, right) = canonical_pair(validate_id(left)?, validate_id(right)?);
        if left.source == right.source {
            return Err(invalid_link("a source link requires different sources"));
        }
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        transaction
            .execute(
                "DELETE FROM source_track_links
                 WHERE left_source = ?1 AND left_native_id = ?2
                   AND right_source = ?3 AND right_native_id = ?4",
                (
                    left.source.as_str(),
                    &left.native_id,
                    right.source.as_str(),
                    &right.native_id,
                ),
            )
            .map_err(sqlite_error)?;
        transaction.commit().map_err(sqlite_error)?;
        Ok(())
    }
}

fn canonical_pair(left: SourceTrackId, right: SourceTrackId) -> (SourceTrackId, SourceTrackId) {
    let left_key = (left.source.as_str(), &left.native_id);
    let right_key = (right.source.as_str(), &right.native_id);
    if left_key <= right_key {
        (left, right)
    } else {
        (right, left)
    }
}

fn validate_id(id: &SourceTrackId) -> Result<SourceTrackId, AppError> {
    SourceTrackId::new(id.source, id.native_id.clone()).map_err(|_| {
        invalid_link("a source track ID contains unsupported characters or is too long")
    })
}

fn stored_id(source: &str, native_id: String) -> Result<SourceTrackId, AppError> {
    let source = MusicSource::from_str(source)
        .map_err(|_| corrupt_link("a saved source track link has an unknown source"))?;
    SourceTrackId::new(source, native_id)
        .map_err(|_| corrupt_link("a saved source track link has an invalid track ID"))
}

fn parse_method(value: &str) -> Result<MatchMethod, AppError> {
    match value {
        "provider_mapping" => Ok(MatchMethod::ProviderMapping),
        "metadata" => Ok(MatchMethod::Metadata),
        "duration" => Ok(MatchMethod::Duration),
        "manual" => Ok(MatchMethod::Manual),
        _ => Err(corrupt_link(
            "a saved source track link has an unknown method",
        )),
    }
}

fn invalid_link(message: &str) -> AppError {
    AppError::new(
        AppErrorKind::InvalidInput,
        "source_track_link_invalid",
        message,
    )
}

fn corrupt_link(message: &str) -> AppError {
    AppError::new(AppErrorKind::Storage, "source_track_link_corrupt", message)
}

fn storage_error(error: StorageError) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        "source_track_link_storage_failed",
        error.to_string(),
    )
}

fn sqlite_error(error: rusqlite::Error) -> AppError {
    storage_error(StorageError::Sqlite(error))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(source: MusicSource, native_id: &str) -> SourceTrackId {
        SourceTrackId::new(source, native_id).expect("valid track ID")
    }

    #[test]
    fn confirmed_links_are_canonical_reversible_and_restorable() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = SourceTrackLinkStore::new(database);
        let netease = id(MusicSource::Netease, "123");
        let qq = id(MusicSource::Qq, "song_mid");
        let link = store.confirm(&qq, &netease, 0.93).expect("confirm link");
        assert_eq!(link.left, netease);
        assert_eq!(link.right, qq);
        assert_eq!(link.method, MatchMethod::Manual);
        assert!(link.user_confirmed);

        let from_left = store.list_for(&netease).expect("list from Netease");
        let from_right = store.list_for(&qq).expect("list from QQ");
        assert_eq!(from_left, from_right);
        assert_eq!(from_left.len(), 1);

        store
            .confirm(&netease, &qq, 0.95)
            .expect("replace duplicate confirmation");
        assert_eq!(store.list_for(&netease).expect("list updated").len(), 1);
        store.remove(&qq, &netease).expect("remove in reverse");
        assert!(store.list_for(&netease).expect("list removed").is_empty());
        store.remove(&netease, &qq).expect("removal is idempotent");
        store.confirm(&netease, &qq, 0.9).expect("restore link");
        assert_eq!(store.list_for(&qq).expect("list restored").len(), 1);
    }

    #[test]
    fn links_validate_source_identity_and_confidence() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = SourceTrackLinkStore::new(database);
        let netease = id(MusicSource::Netease, "123");
        let other_netease = id(MusicSource::Netease, "456");
        let qq = id(MusicSource::Qq, "song_mid");
        for confidence in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            assert_eq!(
                store
                    .confirm(&netease, &qq, confidence)
                    .expect_err("invalid confidence")
                    .code,
                "source_track_link_invalid"
            );
        }
        assert!(store.confirm(&netease, &other_netease, 0.9).is_err());
        assert!(store
            .list_for(&SourceTrackId {
                source: MusicSource::Qq,
                native_id: "../invalid".to_string(),
            })
            .is_err());
    }
}
