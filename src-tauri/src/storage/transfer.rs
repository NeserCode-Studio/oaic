use std::{
    collections::HashSet,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use rand::Rng;

use crate::domain::{
    model::{
        ExportedLocalPlaylist, LibraryExport, LibraryImportSummary, MatchMethod, SourceTrackLink,
        Track,
    },
    AppError, AppErrorKind, SourceTrackId,
};

use super::{Database, StorageError};

const EXPORT_VERSION: u32 = 1;
const MAX_PLAYLIST_NAME_CHARS: usize = 80;
const MAX_LOCAL_PLAYLISTS: u64 = 200;
const MAX_TRACKS_PER_PLAYLIST: u64 = 5_000;
const MAX_TRACK_JSON_BYTES: usize = 128 * 1024;

type PreparedTrack = (SourceTrackId, String);
type PreparedPlaylist = (String, Vec<PreparedTrack>);

#[derive(Clone)]
pub struct LibraryTransferStore {
    database: Arc<Database>,
}

impl LibraryTransferStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn export(&self) -> Result<LibraryExport, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let playlists = read_playlists(&connection)?;
        let source_links = read_source_links(&connection)?;
        Ok(LibraryExport {
            version: EXPORT_VERSION,
            generated_at_ms: now_ms(),
            playlists,
            source_links,
        })
    }

    pub fn import(&self, export: &LibraryExport) -> Result<LibraryImportSummary, AppError> {
        validate_export(export)?;
        let prepared = prepare_playlists(&export.playlists)?;
        let links = prepare_links(&export.source_links)?;
        let now_value = now_ms();
        let now = i64::try_from(now_value).map_err(|_| {
            storage_protocol_error("library_import_timestamp_overflow", "invalid time")
        })?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(sqlite_error)?;

        let existing = transaction
            .query_row(
                "SELECT COUNT(*) FROM playlists WHERE owner_type = 'local'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(sqlite_error)?;
        let total = existing + prepared.len() as i64;
        if u64::try_from(total).unwrap_or(u64::MAX) > MAX_LOCAL_PLAYLISTS {
            return Err(invalid_input(
                "library_import_playlist_limit_reached",
                "the local playlist limit would be exceeded",
            ));
        }

        let mut track_count = 0_usize;
        for (index, (name, tracks)) in prepared.into_iter().enumerate() {
            let playlist_id = import_playlist_id(now_value, index)?;
            transaction
                .execute(
                    "INSERT INTO playlists
                     (id, owner_type, title, updated_at_ms)
                     VALUES (?1, 'local', ?2, ?3)",
                    (&playlist_id, &name, now),
                )
                .map_err(sqlite_error)?;
            for (position, (track_id, track_json)) in tracks.into_iter().enumerate() {
                transaction
                    .execute(
                        "INSERT INTO playlist_items
                         (playlist_id, track_source, track_native_id, position,
                          added_at_ms, track_json)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        (
                            &playlist_id,
                            track_id.source.as_str(),
                            &track_id.native_id,
                            position as i64,
                            now,
                            track_json,
                        ),
                    )
                    .map_err(sqlite_error)?;
                track_count += 1;
            }
        }

        for link in &links {
            let (left, right) = canonical_pair(link.left.clone(), link.right.clone());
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
                        left.source.as_str(),
                        &left.native_id,
                        right.source.as_str(),
                        &right.native_id,
                        link.confidence,
                        now,
                    ),
                )
                .map_err(sqlite_error)?;
        }

        transaction.commit().map_err(sqlite_error)?;
        Ok(LibraryImportSummary {
            playlists: export.playlists.len(),
            tracks: track_count,
            source_links: links.len(),
        })
    }
}

fn read_playlists(
    connection: &rusqlite::Connection,
) -> Result<Vec<ExportedLocalPlaylist>, AppError> {
    let mut playlist_statement = connection
        .prepare(
            "SELECT id, title FROM playlists
             WHERE owner_type = 'local'
             ORDER BY updated_at_ms DESC, id",
        )
        .map_err(sqlite_error)?;
    let playlists = playlist_statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(sqlite_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sqlite_error)?;
    drop(playlist_statement);

    let mut result = Vec::with_capacity(playlists.len());
    for (playlist_id, name) in playlists {
        let mut statement = connection
            .prepare(
                "SELECT track_json FROM playlist_items
                 WHERE playlist_id = ?1 AND track_json <> '{}'
                 ORDER BY position, added_at_ms",
            )
            .map_err(sqlite_error)?;
        let tracks = statement
            .query_map([playlist_id], |row| row.get::<_, String>(0))
            .map_err(sqlite_error)?
            .map(|row| {
                let payload = row.map_err(sqlite_error)?;
                serde_json::from_str::<Track>(&payload).map_err(|_| {
                    storage_protocol_error(
                        "library_export_playlist_track_corrupt",
                        "a saved local playlist track is invalid",
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        result.push(ExportedLocalPlaylist { name, tracks });
    }
    Ok(result)
}

fn read_source_links(connection: &rusqlite::Connection) -> Result<Vec<SourceTrackLink>, AppError> {
    let mut statement = connection
        .prepare(
            "SELECT left_source, left_native_id, right_source, right_native_id,
                    confidence, created_at_ms
             FROM source_track_links
             WHERE user_confirmed = 1
             ORDER BY created_at_ms, left_native_id, right_native_id",
        )
        .map_err(sqlite_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, f32>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(sqlite_error)?;
    let mut links = Vec::new();
    for row in rows {
        let (left_source, left_id, right_source, right_id, confidence, created_at_ms) =
            row.map_err(sqlite_error)?;
        let left = stored_id(&left_source, left_id)?;
        let right = stored_id(&right_source, right_id)?;
        let link = SourceTrackLink::new(
            left,
            right,
            MatchMethod::Manual,
            confidence,
            true,
            u64::try_from(created_at_ms).unwrap_or_default(),
        )
        .map_err(|_| {
            storage_protocol_error(
                "library_export_source_link_corrupt",
                "a saved source link is invalid",
            )
        })?;
        links.push(link);
    }
    Ok(links)
}

fn validate_export(export: &LibraryExport) -> Result<(), AppError> {
    if export.version != EXPORT_VERSION {
        return Err(invalid_input(
            "library_export_version_unsupported",
            "the library export version is unsupported",
        ));
    }
    if export.playlists.len() as u64 > MAX_LOCAL_PLAYLISTS {
        return Err(invalid_input(
            "library_export_playlist_limit",
            "the export contains too many playlists",
        ));
    }
    Ok(())
}

fn prepare_playlists(
    playlists: &[ExportedLocalPlaylist],
) -> Result<Vec<PreparedPlaylist>, AppError> {
    let mut prepared = Vec::with_capacity(playlists.len());
    for playlist in playlists {
        let name = validate_name(&playlist.name)?;
        if playlist.tracks.len() as u64 > MAX_TRACKS_PER_PLAYLIST {
            return Err(invalid_input(
                "library_import_track_limit",
                "an imported playlist contains too many tracks",
            ));
        }
        let mut tracks = Vec::with_capacity(playlist.tracks.len());
        let mut seen = HashSet::new();
        for track in &playlist.tracks {
            let track_id = SourceTrackId::new(track.id.source, track.id.native_id.clone())
                .map_err(AppError::invalid_input)?;
            if !seen.insert(track_id.clone()) {
                continue;
            }
            let track_json = serde_json::to_string(track).map_err(|_| {
                invalid_input(
                    "library_import_track_invalid",
                    "track metadata cannot be imported",
                )
            })?;
            if track_json.len() > MAX_TRACK_JSON_BYTES {
                return Err(invalid_input(
                    "library_import_track_too_large",
                    "track metadata is too large to import",
                ));
            }
            tracks.push((track_id, track_json));
        }
        prepared.push((name, tracks));
    }
    Ok(prepared)
}

fn prepare_links(links: &[SourceTrackLink]) -> Result<Vec<SourceTrackLink>, AppError> {
    let mut prepared = Vec::with_capacity(links.len());
    let mut seen = HashSet::new();
    for link in links {
        if !link.user_confirmed || link.method != MatchMethod::Manual {
            return Err(invalid_input(
                "library_import_link_invalid",
                "only user-confirmed manual links can be imported",
            ));
        }
        let left = SourceTrackId::new(link.left.source, link.left.native_id.clone())
            .map_err(AppError::invalid_input)?;
        let right = SourceTrackId::new(link.right.source, link.right.native_id.clone())
            .map_err(AppError::invalid_input)?;
        let link = SourceTrackLink::new(
            left,
            right,
            MatchMethod::Manual,
            link.confidence,
            true,
            link.created_at_ms,
        )
        .map_err(|_| invalid_input("library_import_link_invalid", "a source link is invalid"))?;
        let (left, right) = canonical_pair(link.left, link.right);
        if !seen.insert((left.clone(), right.clone())) {
            continue;
        }
        prepared.push(SourceTrackLink {
            left,
            right,
            method: MatchMethod::Manual,
            confidence: link.confidence,
            user_confirmed: true,
            created_at_ms: link.created_at_ms,
        });
    }
    Ok(prepared)
}

fn import_playlist_id(now: u64, index: usize) -> Result<String, AppError> {
    let id = format!(
        "local-import-{now:013}-{index:03}-{:016x}",
        rand::thread_rng().gen::<u64>()
    );
    if id.len() <= 80
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        Ok(id)
    } else {
        Err(AppError::internal("library_import_id_generation_failed"))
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

fn stored_id(source: &str, native_id: String) -> Result<SourceTrackId, AppError> {
    let source = source
        .parse()
        .map_err(|_| storage_protocol_error("library_export_source_invalid", "unknown source"))?;
    SourceTrackId::new(source, native_id).map_err(AppError::invalid_input)
}

fn validate_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    let length = name.chars().count();
    if name.is_empty() || length > MAX_PLAYLIST_NAME_CHARS {
        return Err(invalid_input(
            "library_import_name_invalid",
            "playlist name must contain 1 to 80 characters",
        ));
    }
    Ok(name.to_string())
}

fn invalid_input(code: &str, message: &str) -> AppError {
    AppError::new(AppErrorKind::InvalidInput, code, message)
}

fn storage_error(error: StorageError) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        "library_transfer_storage_failed",
        error.to_string(),
    )
}

fn sqlite_error(error: rusqlite::Error) -> AppError {
    storage_error(StorageError::Sqlite(error))
}

fn storage_protocol_error(code: &str, message: &str) -> AppError {
    AppError::new(AppErrorKind::Storage, code, message)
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
    use crate::domain::{
        model::{AlbumSummary, ArtistSummary, Availability},
        MusicSource, SourceId,
    };
    use crate::storage::{Database, LocalPlaylistStore, SourceTrackLinkStore};

    use super::*;

    fn track(source: MusicSource, native_id: &str) -> Track {
        Track {
            id: SourceTrackId::new(source, native_id).expect("track ID"),
            title: format!("Track {native_id}"),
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
    fn library_export_roundtrips_playlists_and_manual_links() {
        let database = Arc::new(Database::in_memory().expect("database"));
        let local_store = LocalPlaylistStore::new(Arc::clone(&database));
        let link_store = SourceTrackLinkStore::new(Arc::clone(&database));
        let playlist = local_store.create("Mixed").expect("playlist");
        let netease = track(MusicSource::Netease, "123");
        let qq = track(MusicSource::Qq, "song_mid");
        local_store
            .add_tracks(
                &playlist.id,
                &[netease.clone(), qq.clone(), netease.clone()],
            )
            .expect("add tracks");
        link_store
            .confirm(&netease.id, &qq.id, 0.93)
            .expect("confirm link");

        let transfer = LibraryTransferStore::new(Arc::clone(&database));
        let export = transfer.export().expect("export library");
        assert_eq!(export.version, 1);
        assert_eq!(export.playlists.len(), 1);
        assert_eq!(
            export.playlists[0].tracks,
            vec![netease.clone(), qq.clone()]
        );
        assert_eq!(export.source_links.len(), 1);
        assert!(export.source_links[0].user_confirmed);

        let summary = transfer.import(&export).expect("import library");
        assert_eq!(summary.playlists, 1);
        assert_eq!(summary.tracks, 2);
        assert_eq!(summary.source_links, 1);
        let playlists = local_store.list().expect("list playlists");
        assert_eq!(playlists.len(), 2);
        let imported = playlists
            .iter()
            .find(|item| item.id != playlist.id)
            .expect("imported playlist");
        let (_, page) = local_store
            .get(&imported.id, crate::providers::PageRequest::default())
            .expect("read imported playlist");
        assert_eq!(page.items, vec![netease, qq]);
        let links = link_store
            .list_for(&SourceTrackId::new(MusicSource::Netease, "123").expect("track ID"))
            .expect("list restored links");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].confidence, 0.93);
    }

    #[test]
    fn invalid_import_writes_no_partial_library() {
        let database = Arc::new(Database::in_memory().expect("database"));
        let local_store = LocalPlaylistStore::new(Arc::clone(&database));
        let existing = local_store.create("Existing").expect("existing playlist");
        let transfer = LibraryTransferStore::new(Arc::clone(&database));
        let mut export = LibraryExport {
            version: 1,
            generated_at_ms: 1_000,
            playlists: vec![ExportedLocalPlaylist {
                name: "Imported".to_string(),
                tracks: vec![track(MusicSource::Netease, "123")],
            }],
            source_links: Vec::new(),
        };
        export.source_links.push(SourceTrackLink {
            left: SourceTrackId::new(MusicSource::Netease, "123").expect("track ID"),
            right: SourceTrackId::new(MusicSource::Netease, "456").expect("track ID"),
            method: MatchMethod::Manual,
            confidence: 0.9,
            user_confirmed: true,
            created_at_ms: 1_000,
        });

        let error = transfer.import(&export).expect_err("invalid link");
        assert_eq!(error.code, "library_import_link_invalid");
        let playlists = local_store.list().expect("list playlists");
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].id, existing.id);
    }
}
