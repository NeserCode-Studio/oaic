use std::sync::Arc;

use rusqlite::OptionalExtension;

use crate::{
    domain::{AppError, AppErrorKind},
    playback::AudioEffectSettings,
};

use super::{Database, StorageError};

const AUDIO_EFFECT_SETTING_KEY: &str = "playback.audio_effects";

#[derive(Clone)]
pub struct AudioEffectStore {
    database: Arc<Database>,
}

impl AudioEffectStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn load(&self) -> Result<AudioEffectSettings, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let value = connection
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [AUDIO_EFFECT_SETTING_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(sqlite_error)?;
        value
            .map(|value| {
                let settings = serde_json::from_str::<AudioEffectSettings>(&value)
                    .map_err(|_| storage_protocol_error())?;
                settings.validate().map_err(|_| storage_protocol_error())?;
                Ok(settings)
            })
            .transpose()
            .map(|value| value.unwrap_or_default())
    }

    pub fn save(&self, settings: &AudioEffectSettings) -> Result<(), AppError> {
        settings.validate()?;
        let value = serde_json::to_string(settings).map_err(|_| storage_protocol_error())?;
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "INSERT INTO settings (key, value, updated_at_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                    updated_at_ms = excluded.updated_at_ms",
                (AUDIO_EFFECT_SETTING_KEY, value, now_ms()?),
            )
            .map_err(sqlite_error)?;
        Ok(())
    }
}

fn now_ms() -> Result<i64, AppError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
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

fn storage_protocol_error() -> AppError {
    AppError {
        code: "audio_effect_setting_corrupt".to_string(),
        kind: AppErrorKind::Storage,
        message: "stored audio effect settings are invalid".to_string(),
        retryable: false,
        provider: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_effect_settings_roundtrip() {
        let database = Arc::new(Database::in_memory().expect("database"));
        let store = AudioEffectStore::new(database);
        assert_eq!(
            store.load().expect("default settings"),
            AudioEffectSettings::default()
        );
        let settings = AudioEffectSettings {
            normalization_enabled: true,
            replay_gain_enabled: true,
            equalizer_enabled: true,
            bass_gain_db: 2.0,
            mid_gain_db: -1.0,
            treble_gain_db: 3.0,
            fade_enabled: true,
            fade_duration_ms: 800,
            gapless_enabled: true,
        };
        store.save(&settings).expect("save settings");
        assert_eq!(store.load().expect("load settings"), settings);
    }

    #[test]
    fn corrupt_audio_effect_settings_fail_explicitly() {
        let database = Arc::new(Database::in_memory().expect("database"));
        database
            .lock()
            .expect("lock database")
            .execute(
                "INSERT INTO settings (key, value, updated_at_ms)
                 VALUES ('playback.audio_effects', '{\"fadeEnabled\":\"yes\"}', 1)",
                [],
            )
            .expect("insert corrupt setting");
        let store = AudioEffectStore::new(database);
        assert_eq!(
            store.load().expect_err("corrupt settings").code,
            "audio_effect_setting_corrupt"
        );
    }

    #[test]
    fn legacy_audio_effect_settings_default_gapless_to_off() {
        let database = Arc::new(Database::in_memory().expect("database"));
        database
            .lock()
            .expect("lock database")
            .execute(
                "INSERT INTO settings (key, value, updated_at_ms)
                 VALUES ('playback.audio_effects', '{\"fadeEnabled\":true}', 1)",
                [],
            )
            .expect("insert legacy setting");
        let store = AudioEffectStore::new(database);
        let settings = store.load().expect("load legacy settings");
        assert!(settings.fade_enabled);
        assert!(!settings.gapless_enabled);
    }
}
