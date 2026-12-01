use std::sync::Arc;

use crate::{
    domain::{
        model::{PlayHistoryEntry, Track},
        AppError, AppErrorKind, SourceTrackId,
    },
    providers::media::now_ms,
};

use super::{Database, StorageError};

const DEFAULT_LIMIT: u32 = 24;
const MAX_LIMIT: u32 = 50;
const MAX_RECENT_ENTRIES: u64 = 200;
const MAX_TRACK_JSON_BYTES: usize = 128 * 1024;

#[derive(Clone)]
pub struct RecentlyPlayedStore {
    database: Arc<Database>,
}

impl RecentlyPlayedStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn record(&self, track: &Track) -> Result<(), AppError> {
        SourceTrackId::new(track.id.source, track.id.native_id.clone())
            .map_err(AppError::invalid_input)?;
        let track_json = serde_json::to_string(track).map_err(|_| {
            storage_protocol_error(
                "recent_play_track_serialize_failed",
                "the played track could not be stored",
            )
        })?;
        if track_json.len() > MAX_TRACK_JSON_BYTES {
            return Err(AppError::new(
                AppErrorKind::InvalidInput,
                "recent_play_track_too_large",
                "the played track metadata is too large to store",
            ));
        }
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;
        transaction
            .execute(
                "INSERT INTO recent_plays
                 (track_source, track_native_id, track_json, played_at_ms, play_count)
                 VALUES (?1, ?2, ?3, ?4, 1)
                 ON CONFLICT(track_source, track_native_id) DO UPDATE SET
                    track_json = excluded.track_json,
                    played_at_ms = excluded.played_at_ms,
                    play_count = recent_plays.play_count + 1",
                (
                    track.id.source.as_str(),
                    &track.id.native_id,
                    track_json,
                    now_ms() as i64,
                ),
            )
            .map_err(sqlite_error)?;
        let count = transaction
            .query_row("SELECT COUNT(*) FROM recent_plays", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(sqlite_error)?;
        if count > MAX_RECENT_ENTRIES as i64 {
            transaction
                .execute(
                    "DELETE FROM recent_plays
                     WHERE rowid IN (
                        SELECT rowid FROM recent_plays
                        ORDER BY played_at_ms DESC
                        LIMIT -1 OFFSET ?1
                     )",
                    [MAX_RECENT_ENTRIES as i64],
                )
                .map_err(sqlite_error)?;
        }
        transaction.commit().map_err(sqlite_error)
    }

    pub fn list(&self, limit: u32) -> Result<Vec<PlayHistoryEntry>, AppError> {
        let limit = if limit == 0 { DEFAULT_LIMIT } else { limit };
        if limit > MAX_LIMIT {
            return Err(AppError::new(
                AppErrorKind::InvalidInput,
                "recent_play_limit_invalid",
                "the recent play limit is outside the supported range",
            ));
        }
        let connection = self.database.lock().map_err(storage_error)?;
        let mut statement = connection
            .prepare(
                "SELECT track_source, track_native_id, track_json,
                        played_at_ms, play_count
                 FROM recent_plays
                 ORDER BY played_at_ms DESC
                 LIMIT ?1",
            )
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map([i64::from(limit)], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .map_err(sqlite_error)?;
        let mut entries = Vec::new();
        for row in rows {
            let (source, native_id, payload, played_at_ms, play_count) =
                row.map_err(sqlite_error)?;
            let track: Track = serde_json::from_str(&payload).map_err(|_| {
                storage_protocol_error(
                    "recent_play_track_corrupt",
                    "a recent play record is invalid",
                )
            })?;
            if track.id.source.as_str() != source || track.id.native_id != native_id {
                return Err(storage_protocol_error(
                    "recent_play_track_mismatch",
                    "a recent play record does not match its track identity",
                ));
            }
            entries.push(PlayHistoryEntry {
                track,
                play_count: u32::try_from(play_count).map_err(|_| {
                    storage_protocol_error(
                        "recent_play_count_corrupt",
                        "a recent play count is invalid",
                    )
                })?,
                played_at_ms: Some(u64::try_from(played_at_ms).map_err(|_| {
                    storage_protocol_error(
                        "recent_play_time_corrupt",
                        "a recent play timestamp is invalid",
                    )
                })?),
            });
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.played_at_ms));
        Ok(entries)
    }
}

fn sqlite_error(error: rusqlite::Error) -> AppError {
    storage_error(StorageError::Sqlite(error))
}

fn storage_error(error: StorageError) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        "recent_play_storage_failed",
        error.to_string(),
    )
}

fn storage_protocol_error(code: &str, message: &str) -> AppError {
    AppError::new(AppErrorKind::Storage, code, message)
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
    fn recent_plays_are_deduplicated_and_sorted_by_latest_play() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = RecentlyPlayedStore::new(database);
        let first = track(MusicSource::Netease, "123");
        let second = track(MusicSource::Qq, "song_mid");

        store.record(&first).expect("record first");
        std::thread::sleep(std::time::Duration::from_millis(2));
        store.record(&second).expect("record second");
        std::thread::sleep(std::time::Duration::from_millis(2));
        store.record(&first).expect("record first again");

        let entries = store.list(8).expect("recent entries");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].track, first);
        assert_eq!(entries[0].play_count, 2);
        assert_eq!(entries[1].track, second);
    }

    #[test]
    fn recent_play_limits_are_bounded() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = RecentlyPlayedStore::new(database);
        assert_eq!(
            store.list(51).expect_err("oversized limit").code,
            "recent_play_limit_invalid"
        );
    }
}
