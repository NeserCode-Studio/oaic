use std::{
    fmt, fs, io,
    path::Path,
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use rusqlite::Connection;

use super::migrations;

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    Sqlite(rusqlite::Error),
    LockPoisoned,
    MigrationChanged(u32),
    FutureVersion(u32),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(_) => formatter.write_str("storage I/O operation failed"),
            Self::Sqlite(error) => write!(formatter, "SQLite operation failed: {error}"),
            Self::LockPoisoned => formatter.write_str("database connection lock is unavailable"),
            Self::MigrationChanged(version) => {
                write!(formatter, "applied migration {version} has changed")
            }
            Self::FutureVersion(version) => {
                write!(
                    formatter,
                    "database schema version {version} is newer than this application"
                )
            }
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Sqlite(error) => Some(error),
            Self::LockPoisoned | Self::MigrationChanged(_) | Self::FutureVersion(_) => None,
        }
    }
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

#[derive(Debug)]
pub struct Database {
    connection: Mutex<Connection>,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        if let Some(parent) = path.as_ref().parent() {
            fs::create_dir_all(parent)?;
        }
        Self::connect(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self, StorageError> {
        Self::connect(Connection::open_in_memory()?)
    }

    pub fn schema_version(&self) -> Result<u32, StorageError> {
        Ok(self
            .lock()?
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    fn connect(connection: Connection) -> Result<Self, StorageError> {
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        let mut database = Self {
            connection: Mutex::new(connection),
        };
        database.migrate()?;
        Ok(database)
    }

    fn migrate(&mut self) -> Result<(), StorageError> {
        migrations::migrate(
            self.connection
                .get_mut()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Connection>, StorageError> {
        self.connection
            .lock()
            .map_err(|_| StorageError::LockPoisoned)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf, process};

    use super::*;

    fn test_path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join(".agent/tmp/storage-tests")
            .join(format!("{name}-{}.db", process::id()))
    }

    #[test]
    fn initial_schema_enforces_foreign_keys_and_cascade() {
        let database = Database::in_memory().expect("create in-memory database");
        assert_eq!(database.schema_version().expect("schema version"), 7);

        let connection = database.lock().expect("lock database");
        connection
            .execute(
                "INSERT INTO playlists (id, owner_type, title) VALUES ('local-1', 'local', 'Test')",
                [],
            )
            .expect("insert local playlist");
        connection
            .execute(
                "INSERT INTO playlist_items
                 (playlist_id, track_source, track_native_id, position, added_at_ms)
                 VALUES ('local-1', 'netease', '123', 0, 1)",
                [],
            )
            .expect("insert playlist item");
        connection
            .execute("DELETE FROM playlists WHERE id = 'local-1'", [])
            .expect("delete playlist");
        let remaining: u32 = connection
            .query_row("SELECT COUNT(*) FROM playlist_items", [], |row| row.get(0))
            .expect("count playlist items");
        assert_eq!(remaining, 0);
    }

    #[test]
    fn reopening_is_idempotent_and_preserves_data() {
        let path = test_path("reopen");
        let _ = fs::remove_file(&path);
        {
            let database = Database::open(&path).expect("create file database");
            database
                .lock()
                .expect("lock database")
                .execute(
                    "INSERT INTO settings (key, value, updated_at_ms)
                     VALUES ('theme', '{\"mode\":\"dark\"}', 1)",
                    [],
                )
                .expect("insert setting");
        }

        let reopened = Database::open(&path).expect("reopen file database");
        assert_eq!(reopened.schema_version().expect("schema version"), 7);
        let migrations: u32 = reopened
            .lock()
            .expect("lock database")
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("count migrations");
        let value: String = reopened
            .lock()
            .expect("lock database")
            .query_row(
                "SELECT value FROM settings WHERE key = 'theme'",
                [],
                |row| row.get(0),
            )
            .expect("read preserved setting");
        assert_eq!(migrations, 7);
        assert_eq!(value, "{\"mode\":\"dark\"}");

        drop(reopened);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn modified_applied_migration_is_rejected() {
        let mut connection = Connection::open_in_memory().expect("in-memory connection");
        migrations::migrate(&mut connection).expect("apply migrations");
        connection
            .execute(
                "UPDATE schema_migrations SET checksum = 'changed' WHERE version = 1",
                [],
            )
            .expect("tamper with migration history");

        assert!(matches!(
            migrations::migrate(&mut connection),
            Err(StorageError::MigrationChanged(1))
        ));
    }

    #[test]
    fn future_database_version_is_rejected() {
        let mut connection = Connection::open_in_memory().expect("in-memory connection");
        connection
            .pragma_update(None, "user_version", 99)
            .expect("set future schema version");

        assert!(matches!(
            migrations::migrate(&mut connection),
            Err(StorageError::FutureVersion(99))
        ));
    }
}
