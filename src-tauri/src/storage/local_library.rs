use std::{
    collections::HashSet,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use rand::Rng;
use rusqlite::{Connection, OptionalExtension, Transaction};

use crate::{
    domain::{
        model::{LocalPlaylist, Track},
        AppError, AppErrorKind, SourceTrackId,
    },
    providers::{Page, PageRequest},
};

use super::{Database, StorageError};

const MAX_PLAYLIST_NAME_CHARS: usize = 80;
const MAX_LOCAL_PLAYLISTS: u64 = 200;
const MAX_TRACKS_PER_PLAYLIST: u64 = 5_000;
const MAX_TRACK_JSON_BYTES: usize = 128 * 1024;

#[derive(Clone)]
pub struct LocalPlaylistStore {
    database: Arc<Database>,
}

impl LocalPlaylistStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn list(&self) -> Result<Vec<LocalPlaylist>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let mut statement = connection
            .prepare(
                "SELECT id, title, updated_at_ms,
                    (SELECT COUNT(*) FROM playlist_items WHERE playlist_id = playlists.id)
                 FROM playlists
                 WHERE owner_type = 'local'
                 ORDER BY updated_at_ms DESC, id",
            )
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map([], read_playlist)
            .map_err(sqlite_error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_error)
    }

    pub fn create(&self, name: &str) -> Result<LocalPlaylist, AppError> {
        let name = validate_name(name)?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        let count = transaction
            .query_row(
                "SELECT COUNT(*) FROM playlists WHERE owner_type = 'local'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(sqlite_error)?;
        if count >= MAX_LOCAL_PLAYLISTS as i64 {
            return Err(invalid_input(
                "local_playlist_limit_reached",
                "the local playlist limit has been reached",
            ));
        }
        let now = now_ms();
        let id = format!("local-{now}-{:016x}", rand::thread_rng().gen::<u64>());
        transaction
            .execute(
                "INSERT INTO playlists
                 (id, owner_type, title, updated_at_ms)
                 VALUES (?1, 'local', ?2, ?3)",
                (&id, &name, now),
            )
            .map_err(sqlite_error)?;
        let playlist = read_playlist_by_id(&transaction, &id)?;
        transaction.commit().map_err(sqlite_error)?;
        Ok(playlist)
    }

    pub fn rename(&self, playlist_id: &str, name: &str) -> Result<LocalPlaylist, AppError> {
        validate_playlist_id(playlist_id)?;
        let name = validate_name(name)?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        read_playlist_by_id(&transaction, playlist_id)?;
        transaction
            .execute(
                "UPDATE playlists SET title = ?2, updated_at_ms = ?3
                 WHERE id = ?1 AND owner_type = 'local'",
                (playlist_id, name, now_ms()),
            )
            .map_err(sqlite_error)?;
        let playlist = read_playlist_by_id(&transaction, playlist_id)?;
        transaction.commit().map_err(sqlite_error)?;
        Ok(playlist)
    }

    pub fn delete(&self, playlist_id: &str) -> Result<(), AppError> {
        validate_playlist_id(playlist_id)?;
        let connection = self.database.lock().map_err(storage_error)?;
        let deleted = connection
            .execute(
                "DELETE FROM playlists WHERE id = ?1 AND owner_type = 'local'",
                [playlist_id],
            )
            .map_err(sqlite_error)?;
        if deleted == 0 {
            return Err(playlist_not_found());
        }
        Ok(())
    }

    pub fn get(
        &self,
        playlist_id: &str,
        page: PageRequest,
    ) -> Result<(LocalPlaylist, Page<Track>), AppError> {
        validate_playlist_id(playlist_id)?;
        page.validate()?;
        let offset = i64::try_from(page.offset())
            .map_err(|_| AppError::invalid_input("page offset is too large"))?;
        let connection = self.database.lock().map_err(storage_error)?;
        let playlist = read_playlist_from_connection(&connection, playlist_id)?;
        let total = connection
            .query_row(
                "SELECT COUNT(*) FROM playlist_items
                 WHERE playlist_id = ?1 AND track_json <> '{}'",
                [playlist_id],
                |row| row.get::<_, i64>(0),
            )
            .map_err(sqlite_error)?;
        let total = u64::try_from(total).map_err(|_| {
            storage_protocol_error("local_playlist_count_corrupt", "invalid track count")
        })?;
        let mut statement = connection
            .prepare(
                "SELECT track_source, track_native_id, track_json
                 FROM playlist_items
                 WHERE playlist_id = ?1 AND track_json <> '{}'
                 ORDER BY position, added_at_ms
                 LIMIT ?2 OFFSET ?3",
            )
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map((playlist_id, page.limit, offset), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(sqlite_error)?;
        let mut tracks = Vec::new();
        for row in rows {
            let (source, native_id, payload) = row.map_err(sqlite_error)?;
            let track: Track = serde_json::from_str(&payload).map_err(|_| {
                storage_protocol_error(
                    "local_playlist_track_corrupt",
                    "a saved local playlist track is invalid",
                )
            })?;
            if track.id.source.as_str() != source || track.id.native_id != native_id {
                return Err(storage_protocol_error(
                    "local_playlist_track_mismatch",
                    "a saved local playlist track does not match its identity",
                ));
            }
            tracks.push(track);
        }
        Ok((playlist, Page::new(tracks, page, Some(total))))
    }

    pub fn add_tracks(
        &self,
        playlist_id: &str,
        tracks: &[Track],
    ) -> Result<LocalPlaylist, AppError> {
        validate_playlist_id(playlist_id)?;
        if tracks.len() as u64 > MAX_TRACKS_PER_PLAYLIST {
            return Err(invalid_input(
                "local_playlist_batch_too_large",
                "too many tracks were supplied",
            ));
        }
        let mut prepared = Vec::with_capacity(tracks.len());
        for track in tracks {
            SourceTrackId::new(track.id.source, track.id.native_id.clone())
                .map_err(AppError::invalid_input)?;
            let track_json = serde_json::to_string(track).map_err(|_| {
                invalid_input(
                    "local_playlist_track_invalid",
                    "track metadata cannot be saved",
                )
            })?;
            if track_json.len() > MAX_TRACK_JSON_BYTES {
                return Err(invalid_input(
                    "local_playlist_track_too_large",
                    "track metadata is too large to save",
                ));
            }
            prepared.push((track.id.clone(), track_json));
        }

        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        read_playlist_by_id(&transaction, playlist_id)?;
        let mut count = transaction
            .query_row(
                "SELECT COUNT(*) FROM playlist_items WHERE playlist_id = ?1",
                [playlist_id],
                |row| row.get::<_, i64>(0),
            )
            .map_err(sqlite_error)?;
        let mut position: i64 = transaction
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_items
                 WHERE playlist_id = ?1",
                [playlist_id],
                |row| row.get(0),
            )
            .map_err(sqlite_error)?;
        let now = now_ms();
        let mut seen = HashSet::new();
        let mut added = 0_u64;
        for (track_id, track_json) in prepared {
            if !seen.insert(track_id.clone()) {
                continue;
            }
            let exists = transaction
                .query_row(
                    "SELECT 1 FROM playlist_items
                     WHERE playlist_id = ?1 AND track_source = ?2 AND track_native_id = ?3",
                    (playlist_id, track_id.source.as_str(), &track_id.native_id),
                    |_| Ok(()),
                )
                .optional()
                .map_err(sqlite_error)?
                .is_some();
            if exists {
                continue;
            }
            if count >= MAX_TRACKS_PER_PLAYLIST as i64 {
                return Err(invalid_input(
                    "local_playlist_track_limit_reached",
                    "the local playlist track limit has been reached",
                ));
            }
            transaction
                .execute(
                    "INSERT INTO playlist_items
                     (playlist_id, track_source, track_native_id, position, added_at_ms, track_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    (
                        playlist_id,
                        track_id.source.as_str(),
                        &track_id.native_id,
                        position,
                        now,
                        track_json,
                    ),
                )
                .map_err(sqlite_error)?;
            position += 1;
            count += 1;
            added += 1;
        }
        if added > 0 {
            touch(&transaction, playlist_id, now)?;
        }
        let playlist = read_playlist_by_id(&transaction, playlist_id)?;
        transaction.commit().map_err(sqlite_error)?;
        Ok(playlist)
    }

    pub fn remove_track(
        &self,
        playlist_id: &str,
        track_id: &SourceTrackId,
    ) -> Result<(), AppError> {
        validate_playlist_id(playlist_id)?;
        let track_id = SourceTrackId::new(track_id.source, track_id.native_id.clone())
            .map_err(AppError::invalid_input)?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        read_playlist_by_id(&transaction, playlist_id)?;
        let position = transaction
            .query_row(
                "SELECT position FROM playlist_items
                 WHERE playlist_id = ?1 AND track_source = ?2 AND track_native_id = ?3",
                (playlist_id, track_id.source.as_str(), &track_id.native_id),
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(sqlite_error)?;
        let Some(position) = position else {
            return Err(AppError::new(
                AppErrorKind::NotFound,
                "local_playlist_track_not_found",
                "the track is not in this local playlist",
            ));
        };
        transaction
            .execute(
                "DELETE FROM playlist_items
                 WHERE playlist_id = ?1 AND track_source = ?2 AND track_native_id = ?3",
                (playlist_id, track_id.source.as_str(), &track_id.native_id),
            )
            .map_err(sqlite_error)?;
        transaction
            .execute(
                "UPDATE playlist_items SET position = position - 1
                 WHERE playlist_id = ?1 AND position > ?2",
                (playlist_id, position),
            )
            .map_err(sqlite_error)?;
        touch(&transaction, playlist_id, now_ms())?;
        transaction.commit().map_err(sqlite_error)?;
        Ok(())
    }

    pub fn reorder_track(
        &self,
        playlist_id: &str,
        track_id: &SourceTrackId,
        new_index: usize,
    ) -> Result<(), AppError> {
        validate_playlist_id(playlist_id)?;
        let track_id = SourceTrackId::new(track_id.source, track_id.native_id.clone())
            .map_err(AppError::invalid_input)?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        read_playlist_by_id(&transaction, playlist_id)?;
        let mut statement = transaction
            .prepare(
                "SELECT track_source, track_native_id FROM playlist_items
                 WHERE playlist_id = ?1 ORDER BY position, added_at_ms",
            )
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map([playlist_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(sqlite_error)?;
        let mut tracks = rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_error)?;
        drop(statement);
        let current_index = tracks
            .iter()
            .position(|(source, native_id)| {
                source == track_id.source.as_str() && native_id == &track_id.native_id
            })
            .ok_or_else(|| {
                AppError::new(
                    AppErrorKind::NotFound,
                    "local_playlist_track_not_found",
                    "the track is not in this local playlist",
                )
            })?;
        if new_index >= tracks.len() {
            return Err(AppError::invalid_input(
                "the new track position is outside the playlist",
            ));
        }
        if current_index != new_index {
            let item = tracks.remove(current_index);
            tracks.insert(new_index, item);
            for (position, (source, native_id)) in tracks.iter().enumerate() {
                transaction
                    .execute(
                        "UPDATE playlist_items SET position = ?4
                         WHERE playlist_id = ?1 AND track_source = ?2 AND track_native_id = ?3",
                        (playlist_id, source, native_id, position as i64),
                    )
                    .map_err(sqlite_error)?;
            }
            touch(&transaction, playlist_id, now_ms())?;
        }
        transaction.commit().map_err(sqlite_error)?;
        Ok(())
    }
}

fn read_playlist_by_id(
    transaction: &Transaction<'_>,
    playlist_id: &str,
) -> Result<LocalPlaylist, AppError> {
    transaction
        .query_row(
            "SELECT id, title, updated_at_ms,
                (SELECT COUNT(*) FROM playlist_items WHERE playlist_id = playlists.id)
             FROM playlists WHERE id = ?1 AND owner_type = 'local'",
            [playlist_id],
            read_playlist,
        )
        .optional()
        .map_err(sqlite_error)?
        .ok_or_else(playlist_not_found)
}

fn read_playlist_from_connection(
    connection: &Connection,
    playlist_id: &str,
) -> Result<LocalPlaylist, AppError> {
    connection
        .query_row(
            "SELECT id, title, updated_at_ms,
                (SELECT COUNT(*) FROM playlist_items WHERE playlist_id = playlists.id)
             FROM playlists WHERE id = ?1 AND owner_type = 'local'",
            [playlist_id],
            read_playlist,
        )
        .optional()
        .map_err(sqlite_error)?
        .ok_or_else(playlist_not_found)
}

fn read_playlist(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalPlaylist> {
    Ok(LocalPlaylist {
        id: row.get(0)?,
        name: row.get(1)?,
        updated_at_ms: u64::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
        track_count: u64::try_from(row.get::<_, i64>(3)?).unwrap_or_default(),
    })
}

fn touch(transaction: &Transaction<'_>, playlist_id: &str, timestamp: i64) -> Result<(), AppError> {
    transaction
        .execute(
            "UPDATE playlists SET updated_at_ms = ?2 WHERE id = ?1",
            (playlist_id, timestamp),
        )
        .map_err(sqlite_error)?;
    Ok(())
}

fn validate_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    let length = name.chars().count();
    if name.is_empty() || length > MAX_PLAYLIST_NAME_CHARS {
        return Err(invalid_input(
            "local_playlist_name_invalid",
            "playlist name must contain 1 to 80 characters",
        ));
    }
    Ok(name.to_string())
}

fn validate_playlist_id(playlist_id: &str) -> Result<(), AppError> {
    if playlist_id.is_empty()
        || playlist_id.len() > 80
        || !playlist_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(invalid_input(
            "local_playlist_id_invalid",
            "local playlist ID is invalid",
        ));
    }
    Ok(())
}

fn playlist_not_found() -> AppError {
    AppError::new(
        AppErrorKind::NotFound,
        "local_playlist_not_found",
        "the local playlist does not exist",
    )
}

fn invalid_input(code: &str, message: &str) -> AppError {
    AppError::new(AppErrorKind::InvalidInput, code, message)
}

fn storage_error(error: StorageError) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        "local_playlist_storage_failed",
        error.to_string(),
    )
}

fn sqlite_error(error: rusqlite::Error) -> AppError {
    storage_error(StorageError::Sqlite(error))
}

fn storage_protocol_error(code: &str, message: &str) -> AppError {
    AppError::new(AppErrorKind::Storage, code, message)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use crate::domain::{
        model::{AlbumSummary, ArtistSummary, Availability},
        MusicSource, SourceId,
    };

    use super::*;

    fn track(source: MusicSource, id: &str) -> Track {
        Track {
            id: SourceTrackId::new(source, id).expect("track ID"),
            title: format!("Track {id}"),
            artists: vec![ArtistSummary {
                id: SourceId::new(source, "artist").expect("artist ID"),
                name: "Artist".to_string(),
            }],
            album: Some(AlbumSummary {
                id: SourceId::new(source, "album").expect("album ID"),
                name: "Album".to_string(),
                cover_url: None,
            }),
            duration_ms: 180_000,
            qualities: Vec::new(),
            availability: Availability::Available,
            introduction: None,
        }
    }

    #[test]
    fn local_playlists_preserve_cross_source_metadata_and_order() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = LocalPlaylistStore::new(database);
        let playlist = store.create("  Mixed queue  ").expect("create playlist");
        assert_eq!(playlist.name, "Mixed queue");
        let netease = track(MusicSource::Netease, "123");
        let qq = track(MusicSource::Qq, "song_mid");
        let saved = store
            .add_tracks(
                &playlist.id,
                &[netease.clone(), qq.clone(), netease.clone()],
            )
            .expect("add tracks");
        assert_eq!(saved.track_count, 2);

        let (_, page) = store
            .get(&playlist.id, PageRequest::new(1, 1).expect("page"))
            .expect("first page");
        assert_eq!(page.total, Some(2));
        assert!(page.has_more);
        assert_eq!(page.items, vec![netease.clone()]);
        store
            .reorder_track(&playlist.id, &qq.id, 0)
            .expect("move QQ track first");
        let (_, page) = store
            .get(&playlist.id, PageRequest::default())
            .expect("reordered tracks");
        assert_eq!(page.items, vec![qq.clone(), netease.clone()]);

        store
            .remove_track(&playlist.id, &qq.id)
            .expect("remove track");
        let renamed = store.rename(&playlist.id, "Renamed").expect("rename");
        assert_eq!(renamed.name, "Renamed");
        assert_eq!(renamed.track_count, 1);
        store.delete(&playlist.id).expect("delete playlist");
        assert_eq!(
            store
                .get(&playlist.id, PageRequest::default())
                .expect_err("deleted playlist")
                .code,
            "local_playlist_not_found"
        );
    }

    #[test]
    fn local_playlist_inputs_are_validated() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = LocalPlaylistStore::new(database);
        assert_eq!(
            store.create("   ").expect_err("blank name").code,
            "local_playlist_name_invalid"
        );
        assert_eq!(
            store.create(&"x".repeat(81)).expect_err("long name").code,
            "local_playlist_name_invalid"
        );
        assert_eq!(
            store
                .get("../cloud", PageRequest::default())
                .expect_err("unsafe ID")
                .code,
            "local_playlist_id_invalid"
        );
    }
}
