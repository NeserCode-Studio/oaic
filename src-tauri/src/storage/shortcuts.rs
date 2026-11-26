use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::OptionalExtension;

use crate::{
    domain::{AppError, AppErrorKind},
    system::hotkeys::GlobalShortcutSettings,
};

use super::{Database, StorageError};

const SHORTCUT_SETTING_KEY: &str = "system.global_shortcuts";

#[derive(Clone)]
pub struct GlobalShortcutStore {
    database: Arc<Database>,
}

impl GlobalShortcutStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn load(&self) -> Result<GlobalShortcutSettings, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let value = connection
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [SHORTCUT_SETTING_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(sqlite_error)?;
        value
            .map(|value| {
                serde_json::from_str::<GlobalShortcutSettings>(&value)
                    .map_err(|_| storage_protocol_error("global_shortcut_setting_corrupt"))
            })
            .transpose()
            .map(|value| value.unwrap_or_default())
    }

    pub fn save(&self, settings: &GlobalShortcutSettings) -> Result<(), AppError> {
        let value = serde_json::to_string(settings)
            .map_err(|_| storage_protocol_error("global_shortcut_setting_serialize_failed"))?;
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "INSERT INTO settings (key, value, updated_at_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                    updated_at_ms = excluded.updated_at_ms",
                (SHORTCUT_SETTING_KEY, value, now_ms()?),
            )
            .map_err(sqlite_error)?;
        Ok(())
    }
}

fn now_ms() -> Result<i64, AppError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as i64)
        .map_err(|_| AppError::internal("system time is before the unix epoch"))
}

fn storage_error(error: StorageError) -> AppError {
    AppError {
        code: "storage_error".to_string(),
        kind: AppErrorKind::Storage,
        message: error.to_string(),
        retryable: false,
        provider: None,
    }
}

fn sqlite_error(error: rusqlite::Error) -> AppError {
    AppError {
        code: "sqlite_error".to_string(),
        kind: AppErrorKind::Storage,
        message: error.to_string(),
        retryable: false,
        provider: None,
    }
}

fn storage_protocol_error(code: &'static str) -> AppError {
    AppError {
        code: code.to_string(),
        kind: AppErrorKind::Storage,
        message: "stored global shortcut settings are invalid".to_string(),
        retryable: false,
        provider: None,
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, path::PathBuf, process, sync::Arc};

    use super::*;

    fn database_path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join(".agent/tmp/shortcut-tests")
            .join(format!("{name}-{}.db", process::id()))
    }

    #[test]
    fn shortcut_settings_roundtrip_after_restart() {
        let path = database_path("roundtrip");
        let _ = fs::remove_file(&path);
        {
            let database = Arc::new(Database::open(&path).expect("open database"));
            let store = GlobalShortcutStore::new(database);
            assert_eq!(
                store.load().expect("default settings"),
                GlobalShortcutSettings::default()
            );
            let settings = GlobalShortcutSettings {
                enabled: true,
                play_pause: Some("Ctrl+Alt+P".to_string()),
                next: Some("Ctrl+Alt+N".to_string()),
                previous: Some("Ctrl+Alt+B".to_string()),
            };
            store.save(&settings).expect("save settings");
        }

        let database = Arc::new(Database::open(&path).expect("reopen database"));
        let store = GlobalShortcutStore::new(database);
        assert_eq!(
            store.load().expect("restored settings"),
            GlobalShortcutSettings {
                enabled: true,
                play_pause: Some("Ctrl+Alt+P".to_string()),
                next: Some("Ctrl+Alt+N".to_string()),
                previous: Some("Ctrl+Alt+B".to_string()),
            }
        );

        drop(store);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn corrupt_shortcut_settings_fail_with_a_storage_error() {
        let database = Arc::new(Database::in_memory().expect("database"));
        database
            .lock()
            .expect("lock database")
            .execute(
                "INSERT INTO settings (key, value, updated_at_ms)
                 VALUES ('system.global_shortcuts', '{\"enabled\":\"yes\"}', 1)",
                [],
            )
            .expect("insert corrupt setting");
        let store = GlobalShortcutStore::new(database);
        assert_eq!(
            store.load().expect_err("corrupt settings").code,
            "global_shortcut_setting_corrupt"
        );
    }
}
