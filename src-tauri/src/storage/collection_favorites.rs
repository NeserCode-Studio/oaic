use std::sync::Arc;

use rusqlite::OptionalExtension;

use crate::{
    domain::{
        model::{Album, Artist, LocalCollectionFavorite, LocalCollectionItem, LocalCollectionKind},
        AppError, AppErrorKind, SourceId,
    },
    providers::media::now_ms,
};

use super::{Database, StorageError};

const MAX_COLLECTION_JSON_BYTES: usize = 256 * 1024;

#[derive(Clone)]
pub struct LocalCollectionFavoriteStore {
    database: Arc<Database>,
}

impl LocalCollectionFavoriteStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn contains(&self, kind: LocalCollectionKind, id: &SourceId) -> Result<bool, AppError> {
        let id = SourceId::new(id.source, id.native_id.clone()).map_err(AppError::invalid_input)?;
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .query_row(
                "SELECT 1 FROM local_collection_favorites
                 WHERE source = ?1 AND kind = ?2 AND native_id = ?3",
                (id.source.as_str(), kind.as_str(), &id.native_id),
                |_| Ok(()),
            )
            .optional()
            .map(|value| value.is_some())
            .map_err(sqlite_error)
    }

    pub fn set(&self, item: &LocalCollectionItem, favorite: bool) -> Result<bool, AppError> {
        let (kind, id, payload) = serialize_item(item)?;
        let connection = self.database.lock().map_err(storage_error)?;
        if !favorite {
            connection
                .execute(
                    "DELETE FROM local_collection_favorites
                     WHERE source = ?1 AND kind = ?2 AND native_id = ?3",
                    (id.source.as_str(), kind.as_str(), &id.native_id),
                )
                .map_err(sqlite_error)?;
            return Ok(false);
        }

        connection
            .execute(
                "INSERT INTO local_collection_favorites
                 (source, kind, native_id, payload_json, favorited_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(source, kind, native_id) DO UPDATE SET
                    payload_json = excluded.payload_json,
                    favorited_at_ms = excluded.favorited_at_ms",
                (
                    id.source.as_str(),
                    kind.as_str(),
                    &id.native_id,
                    payload,
                    now_ms() as i64,
                ),
            )
            .map_err(sqlite_error)?;
        Ok(true)
    }

    pub fn list(&self) -> Result<Vec<LocalCollectionFavorite>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let mut statement = connection
            .prepare(
                "SELECT source, kind, native_id, payload_json, favorited_at_ms
                 FROM local_collection_favorites
                 ORDER BY favorited_at_ms DESC, source, native_id",
            )
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .map_err(sqlite_error)?;
        let mut favorites = Vec::new();
        for row in rows {
            let (source, kind, native_id, payload, favorited_at_ms) = row.map_err(sqlite_error)?;
            favorites.push(decode_favorite(
                source,
                kind,
                native_id,
                payload,
                favorited_at_ms,
            )?);
        }
        Ok(favorites)
    }
}

fn serialize_item(
    item: &LocalCollectionItem,
) -> Result<(LocalCollectionKind, SourceId, String), AppError> {
    let (kind, id, payload) = match item {
        LocalCollectionItem::Album { album } => (
            LocalCollectionKind::Album,
            album.id.clone(),
            serde_json::to_string(album),
        ),
        LocalCollectionItem::Artist { artist } => (
            LocalCollectionKind::Artist,
            artist.id.clone(),
            serde_json::to_string(artist),
        ),
    };
    let id = SourceId::new(id.source, id.native_id).map_err(AppError::invalid_input)?;
    let payload = payload.map_err(|_| {
        storage_protocol_error(
            "local_collection_serialize_failed",
            "collection metadata could not be stored",
        )
    })?;
    if payload.len() > MAX_COLLECTION_JSON_BYTES {
        return Err(AppError::new(
            AppErrorKind::InvalidInput,
            "local_collection_too_large",
            "collection metadata is too large to store",
        ));
    }
    Ok((kind, id, payload))
}

fn decode_favorite(
    source: String,
    kind: String,
    native_id: String,
    payload: String,
    favorited_at_ms: i64,
) -> Result<LocalCollectionFavorite, AppError> {
    let favorited_at_ms = u64::try_from(favorited_at_ms).map_err(|_| {
        storage_protocol_error(
            "local_collection_time_corrupt",
            "a local collection favorite timestamp is invalid",
        )
    })?;
    match kind.as_str() {
        "album" => {
            let album: Album = serde_json::from_str(&payload).map_err(|_| {
                storage_protocol_error(
                    "local_collection_album_corrupt",
                    "a saved album favorite is invalid",
                )
            })?;
            validate_identity(&source, &native_id, &album.id)?;
            Ok(LocalCollectionFavorite::Album {
                album,
                favorited_at_ms,
            })
        }
        "artist" => {
            let artist: Artist = serde_json::from_str(&payload).map_err(|_| {
                storage_protocol_error(
                    "local_collection_artist_corrupt",
                    "a saved artist favorite is invalid",
                )
            })?;
            validate_identity(&source, &native_id, &artist.id)?;
            Ok(LocalCollectionFavorite::Artist {
                artist,
                favorited_at_ms,
            })
        }
        _ => Err(storage_protocol_error(
            "local_collection_kind_corrupt",
            "a saved collection kind is invalid",
        )),
    }
}

fn validate_identity(source: &str, native_id: &str, id: &SourceId) -> Result<(), AppError> {
    if id.source.as_str() != source || id.native_id != native_id {
        return Err(storage_protocol_error(
            "local_collection_identity_mismatch",
            "a saved collection favorite does not match its identity",
        ));
    }
    Ok(())
}

fn sqlite_error(error: rusqlite::Error) -> AppError {
    storage_error(StorageError::Sqlite(error))
}

fn storage_error(error: StorageError) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        "local_collection_storage_failed",
        error.to_string(),
    )
}

fn storage_protocol_error(code: &str, message: &str) -> AppError {
    AppError::new(AppErrorKind::Storage, code, message)
}

#[cfg(test)]
mod tests {
    use crate::domain::MusicSource;

    use super::*;

    fn album(id: &str) -> Album {
        Album {
            id: SourceId::new(MusicSource::Netease, id).expect("album ID"),
            name: format!("Album {id}"),
            cover_url: None,
            release_date: Some("2026-12-01".to_string()),
            track_count: Some(10),
        }
    }

    fn artist(id: &str) -> Artist {
        Artist {
            id: SourceId::new(MusicSource::Qq, id).expect("artist ID"),
            name: format!("Artist {id}"),
            avatar_url: None,
            biography: Some("Biography".to_string()),
        }
    }

    #[test]
    fn album_and_artist_favorites_are_independent_and_removable() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = LocalCollectionFavoriteStore::new(database);
        let album = album("20");
        let artist = artist("artist_mid");
        let album_item = LocalCollectionItem::Album {
            album: album.clone(),
        };
        let artist_item = LocalCollectionItem::Artist {
            artist: artist.clone(),
        };

        assert!(!store
            .contains(LocalCollectionKind::Album, &album.id)
            .expect("initial album state"));
        assert!(store.set(&album_item, true).expect("save album"));
        assert!(store.set(&artist_item, true).expect("save artist"));
        assert!(store
            .contains(LocalCollectionKind::Album, &album.id)
            .expect("album state"));
        assert!(store
            .contains(LocalCollectionKind::Artist, &artist.id)
            .expect("artist state"));

        let favorites = store.list().expect("list favorites");
        assert_eq!(favorites.len(), 2);
        assert!(favorites.iter().any(|favorite| matches!(
            favorite,
            LocalCollectionFavorite::Album { album: saved, .. } if saved == &album
        )));
        assert!(favorites.iter().any(|favorite| matches!(
            favorite,
            LocalCollectionFavorite::Artist { artist: saved, .. } if saved == &artist
        )));

        assert!(!store.set(&album_item, false).expect("remove album"));
        assert!(!store
            .contains(LocalCollectionKind::Album, &album.id)
            .expect("removed album state"));
        assert!(store
            .contains(LocalCollectionKind::Artist, &artist.id)
            .expect("artist remains"));
    }

    #[test]
    fn corrupt_collection_payload_is_rejected() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = LocalCollectionFavoriteStore::new(Arc::clone(&database));
        store
            .set(&LocalCollectionItem::Album { album: album("20") }, true)
            .expect("save album");
        database
            .lock()
            .expect("lock database")
            .execute(
                "UPDATE local_collection_favorites
                 SET payload_json = '{\"id\":{\"source\":\"netease\",\"nativeId\":\"other\"}}'",
                [],
            )
            .expect("tamper payload");

        assert_eq!(
            store.list().expect_err("corrupt payload").code,
            "local_collection_album_corrupt"
        );
    }
}
