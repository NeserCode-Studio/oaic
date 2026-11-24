use rusqlite::{Connection, OptionalExtension, Transaction};
use sha2::{Digest as _, Sha256};

use super::StorageError;

struct Migration {
    version: u32,
    name: &'static str,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "initial_music_schema",
    sql: r#"
        CREATE TABLE tracks (
            source TEXT NOT NULL CHECK (source IN ('netease', 'qq')),
            native_id TEXT NOT NULL,
            revision TEXT NOT NULL DEFAULT 'v1',
            title TEXT NOT NULL,
            duration_ms INTEGER NOT NULL CHECK (duration_ms >= 0),
            metadata_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata_json)),
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (source, native_id)
        ) STRICT;

        CREATE TABLE artists (
            source TEXT NOT NULL CHECK (source IN ('netease', 'qq')),
            native_id TEXT NOT NULL,
            name TEXT NOT NULL,
            metadata_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata_json)),
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (source, native_id)
        ) STRICT;

        CREATE TABLE albums (
            source TEXT NOT NULL CHECK (source IN ('netease', 'qq')),
            native_id TEXT NOT NULL,
            name TEXT NOT NULL,
            metadata_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata_json)),
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (source, native_id)
        ) STRICT;

        CREATE TABLE playlists (
            id TEXT PRIMARY KEY,
            owner_type TEXT NOT NULL CHECK (
                owner_type IN ('public', 'owned', 'subscribed', 'local')
            ),
            source TEXT CHECK (source IN ('netease', 'qq')),
            native_id TEXT,
            title TEXT NOT NULL,
            synced_at_ms INTEGER,
            CHECK (
                (owner_type = 'local' AND source IS NULL AND native_id IS NULL)
                OR (owner_type != 'local' AND source IS NOT NULL AND native_id IS NOT NULL)
            )
        ) STRICT;

        CREATE TABLE playlist_items (
            playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            track_source TEXT NOT NULL CHECK (track_source IN ('netease', 'qq')),
            track_native_id TEXT NOT NULL,
            position INTEGER NOT NULL CHECK (position >= 0),
            added_at_ms INTEGER NOT NULL,
            PRIMARY KEY (playlist_id, track_source, track_native_id)
        ) STRICT;

        CREATE TABLE source_track_links (
            left_source TEXT NOT NULL CHECK (left_source IN ('netease', 'qq')),
            left_native_id TEXT NOT NULL,
            right_source TEXT NOT NULL CHECK (right_source IN ('netease', 'qq')),
            right_native_id TEXT NOT NULL,
            confidence REAL NOT NULL CHECK (confidence BETWEEN 0.0 AND 1.0),
            method TEXT NOT NULL CHECK (
                method IN ('provider_mapping', 'metadata', 'duration', 'manual')
            ),
            user_confirmed INTEGER NOT NULL CHECK (user_confirmed IN (0, 1)),
            created_at_ms INTEGER NOT NULL,
            CHECK (left_source != right_source),
            PRIMARY KEY (
                left_source,
                left_native_id,
                right_source,
                right_native_id
            )
        ) STRICT;

        CREATE TABLE lyrics (
            track_source TEXT NOT NULL CHECK (track_source IN ('netease', 'qq')),
            track_native_id TEXT NOT NULL,
            kind TEXT NOT NULL CHECK (kind IN ('original', 'translation', 'romanization')),
            language TEXT NOT NULL,
            content_hash TEXT NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (track_source, track_native_id, kind, language)
        ) STRICT;

        CREATE TABLE media_cache (
            cache_key TEXT PRIMARY KEY,
            file_path TEXT NOT NULL UNIQUE,
            size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
            expires_at_ms INTEGER,
            last_access_at_ms INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE playback_state (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            queue_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(queue_json)),
            current_index INTEGER,
            position_ms INTEGER NOT NULL DEFAULT 0 CHECK (position_ms >= 0),
            mode TEXT NOT NULL DEFAULT 'sequential' CHECK (
                mode IN ('sequential', 'loop', 'repeat_one', 'shuffle')
            ),
            volume REAL NOT NULL DEFAULT 1.0 CHECK (volume BETWEEN 0.0 AND 1.0),
            saved_at_ms INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE accounts (
            source TEXT NOT NULL CHECK (source IN ('netease', 'qq')),
            user_id TEXT NOT NULL,
            nickname TEXT,
            avatar TEXT,
            status TEXT NOT NULL CHECK (status IN ('stored', 'expired')),
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (source, user_id)
        ) STRICT;

        CREATE TABLE play_history (
            id INTEGER PRIMARY KEY,
            track_source TEXT NOT NULL CHECK (track_source IN ('netease', 'qq')),
            track_native_id TEXT NOT NULL,
            played_at_ms INTEGER NOT NULL,
            duration_played_ms INTEGER NOT NULL CHECK (duration_played_ms >= 0)
        ) STRICT;

        CREATE TABLE settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL CHECK (json_valid(value)),
            updated_at_ms INTEGER NOT NULL
        ) STRICT;

        CREATE INDEX playlist_items_track_idx
            ON playlist_items(track_source, track_native_id);
        CREATE INDEX playlist_items_position_idx
            ON playlist_items(playlist_id, position);
        CREATE UNIQUE INDEX playlists_remote_identity_idx
            ON playlists(source, native_id) WHERE source IS NOT NULL;
        CREATE INDEX source_track_links_right_idx
            ON source_track_links(right_source, right_native_id);
        CREATE INDEX media_cache_lru_idx
            ON media_cache(last_access_at_ms);
        CREATE INDEX play_history_played_at_idx
            ON play_history(played_at_ms DESC);
    "#,
}];

pub(super) fn migrate(connection: &mut Connection) -> Result<(), StorageError> {
    let current_version: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let latest_version = MIGRATIONS
        .last()
        .map(|migration| migration.version)
        .unwrap_or(0);
    if current_version > latest_version {
        return Err(StorageError::FutureVersion(current_version));
    }

    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            checksum TEXT NOT NULL,
            applied_at_ms INTEGER NOT NULL
        ) STRICT;",
    )?;

    for migration in MIGRATIONS {
        let checksum = format!("{:x}", Sha256::digest(migration.sql.as_bytes()));
        let applied = connection
            .query_row(
                "SELECT checksum FROM schema_migrations WHERE version = ?1",
                [migration.version],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if let Some(applied) = applied {
            if applied != checksum {
                return Err(StorageError::MigrationChanged(migration.version));
            }
            continue;
        }

        apply(connection, migration, &checksum)?;
    }
    Ok(())
}

fn apply(
    connection: &mut Connection,
    migration: &Migration,
    checksum: &str,
) -> Result<(), StorageError> {
    let transaction = connection.transaction()?;
    transaction.execute_batch(migration.sql)?;
    transaction.execute(
        "INSERT INTO schema_migrations (version, name, checksum, applied_at_ms)
         VALUES (?1, ?2, ?3, ?4)",
        (
            migration.version,
            migration.name,
            checksum,
            current_time_ms(),
        ),
    )?;
    set_user_version(&transaction, migration.version)?;
    transaction.commit()?;
    Ok(())
}

fn set_user_version(transaction: &Transaction<'_>, version: u32) -> Result<(), rusqlite::Error> {
    transaction.pragma_update(None, "user_version", version)
}

fn current_time_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}
