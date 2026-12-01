use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension};

use crate::domain::{
    model::{AudioQuality, DownloadJob, DownloadState, QualityLevel, Track},
    AppError, AppErrorKind,
};

use super::{Database, StorageError};

const JOB_COLUMNS: &str = "id, track_json, requested_quality, state, downloaded_bytes,
    total_bytes, quality_json, file_name, error_json, created_at_ms, updated_at_ms, directory_path";

const DIRECTORY_SETTING_KEY: &str = "downloads.directory";
const SPEED_LIMIT_SETTING_KEY: &str = "downloads.speed_limit_bytes_per_second";

#[derive(Clone)]
pub struct DownloadStore {
    database: Arc<Database>,
}

impl DownloadStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn create(
        &self,
        track: Track,
        quality: QualityLevel,
        directory: &Path,
    ) -> Result<DownloadJob, AppError> {
        let requested_quality = requested_quality_name(quality)?;
        let track_json = serde_json::to_string(&track)
            .map_err(|_| storage_protocol_error("download_track_serialize_failed"))?;
        let directory = directory.to_string_lossy().into_owned();
        let now = now_ms()?;
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "INSERT INTO download_jobs
                 (track_source, track_native_id, track_json, requested_quality, state,
                  downloaded_bytes, directory_path, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, 'queued', 0, ?5, ?6, ?6)",
                (
                    track.id.source.as_str(),
                    &track.id.native_id,
                    track_json,
                    requested_quality,
                    directory,
                    now,
                ),
            )
            .map_err(sqlite_error)?;
        read_job(&connection, connection.last_insert_rowid())?.ok_or_else(download_not_found)
    }

    pub fn saved_directory(&self) -> Result<Option<PathBuf>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let value = connection
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [DIRECTORY_SETTING_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(sqlite_error)?;
        value
            .map(|value| {
                serde_json::from_str::<String>(&value)
                    .map(PathBuf::from)
                    .map_err(|_| storage_protocol_error("download_directory_setting_corrupt"))
            })
            .transpose()
    }

    pub fn save_directory(&self, directory: &Path) -> Result<(), AppError> {
        let value = serde_json::to_string(&directory.to_string_lossy())
            .map_err(|_| storage_protocol_error("download_directory_serialize_failed"))?;
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "INSERT INTO settings (key, value, updated_at_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                    updated_at_ms = excluded.updated_at_ms",
                (DIRECTORY_SETTING_KEY, value, now_ms()?),
            )
            .map_err(sqlite_error)?;
        Ok(())
    }

    pub fn saved_speed_limit(&self) -> Result<Option<u64>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let value = connection
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [SPEED_LIMIT_SETTING_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(sqlite_error)?;
        value
            .map(|value| {
                serde_json::from_str::<u64>(&value)
                    .map_err(|_| storage_protocol_error("download_speed_limit_setting_corrupt"))
            })
            .transpose()
    }

    pub fn save_speed_limit(&self, bytes_per_second: u64) -> Result<(), AppError> {
        let value = serde_json::to_string(&bytes_per_second)
            .map_err(|_| storage_protocol_error("download_speed_limit_serialize_failed"))?;
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "INSERT INTO settings (key, value, updated_at_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                    updated_at_ms = excluded.updated_at_ms",
                (SPEED_LIMIT_SETTING_KEY, value, now_ms()?),
            )
            .map_err(sqlite_error)?;
        Ok(())
    }

    pub fn backfill_directories(&self, directory: &Path) -> Result<usize, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "UPDATE download_jobs SET directory_path = ?1 WHERE directory_path = ''",
                [directory.to_string_lossy()],
            )
            .map_err(sqlite_error)
    }

    pub fn get(&self, id: u64) -> Result<DownloadJob, AppError> {
        let id = job_id(id)?;
        let connection = self.database.lock().map_err(storage_error)?;
        read_job(&connection, id)?.ok_or_else(download_not_found)
    }

    pub fn list(&self) -> Result<Vec<DownloadJob>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let mut statement = connection
            .prepare(&format!(
                "SELECT {JOB_COLUMNS} FROM download_jobs ORDER BY created_at_ms DESC, id DESC"
            ))
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map([], read_job_row)
            .map_err(sqlite_error)?;
        rows.map(|row| {
            row.map_err(sqlite_error)?
                .into_job()
                .map_err(|_| storage_protocol_error("download_job_corrupt"))
        })
        .collect()
    }

    pub fn next_queued(&self) -> Result<Option<DownloadJob>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .query_row(
                &format!(
                    "SELECT {JOB_COLUMNS} FROM download_jobs
                     WHERE state = 'queued' ORDER BY created_at_ms, id LIMIT 1"
                ),
                [],
                read_job_row,
            )
            .optional()
            .map_err(sqlite_error)?
            .map(JobRow::into_job)
            .transpose()
    }

    pub fn mark_downloading(&self, id: u64) -> Result<Option<DownloadJob>, AppError> {
        self.transition(
            id,
            "UPDATE download_jobs SET state = 'downloading', error_json = NULL,
                updated_at_ms = ?2 WHERE id = ?1 AND state = 'queued'",
        )
    }

    pub fn pause(&self, id: u64) -> Result<Option<DownloadJob>, AppError> {
        self.transition(
            id,
            "UPDATE download_jobs SET state = 'paused', updated_at_ms = ?2
             WHERE id = ?1 AND state IN ('queued', 'downloading')",
        )
    }

    pub fn resume(&self, id: u64) -> Result<Option<DownloadJob>, AppError> {
        self.transition(
            id,
            "UPDATE download_jobs SET state = 'queued', updated_at_ms = ?2
             WHERE id = ?1 AND state = 'paused'",
        )
    }

    pub fn retry(&self, id: u64) -> Result<Option<DownloadJob>, AppError> {
        self.transition(
            id,
            "UPDATE download_jobs SET state = 'queued', error_json = NULL, updated_at_ms = ?2
             WHERE id = ?1 AND state = 'failed'",
        )
    }

    pub fn cancel(&self, id: u64) -> Result<Option<DownloadJob>, AppError> {
        self.transition(
            id,
            "UPDATE download_jobs SET state = 'cancelled', error_json = NULL,
                updated_at_ms = ?2
             WHERE id = ?1 AND state NOT IN ('completed', 'cancelled')",
        )
    }

    pub fn progress(
        &self,
        id: u64,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    ) -> Result<Option<DownloadJob>, AppError> {
        if total_bytes.is_some_and(|total| downloaded_bytes > total) {
            return Err(AppError::invalid_input(
                "downloaded bytes cannot exceed the total",
            ));
        }
        let id = job_id(id)?;
        let downloaded = sqlite_u64(downloaded_bytes)?;
        let total = total_bytes.map(sqlite_u64).transpose()?;
        let now = now_ms()?;
        let connection = self.database.lock().map_err(storage_error)?;
        let changed = connection
            .execute(
                "UPDATE download_jobs SET downloaded_bytes = ?2, total_bytes = ?3,
                    updated_at_ms = ?4
                 WHERE id = ?1 AND state NOT IN ('completed', 'cancelled')",
                (id, downloaded, total, now),
            )
            .map_err(sqlite_error)?;
        if changed == 0 {
            return Ok(None);
        }
        read_job(&connection, id)
    }

    pub fn complete(
        &self,
        id: u64,
        size_bytes: u64,
        quality: &AudioQuality,
        file_name: &str,
    ) -> Result<Option<DownloadJob>, AppError> {
        let id = job_id(id)?;
        let size = sqlite_u64(size_bytes)?;
        let quality_json = serde_json::to_string(quality)
            .map_err(|_| storage_protocol_error("download_quality_serialize_failed"))?;
        let now = now_ms()?;
        let connection = self.database.lock().map_err(storage_error)?;
        let changed = connection
            .execute(
                "UPDATE download_jobs SET state = 'completed', downloaded_bytes = ?2,
                    total_bytes = ?2, quality_json = ?3, file_name = ?4,
                    error_json = NULL, updated_at_ms = ?5
                 WHERE id = ?1 AND state != 'cancelled'",
                (id, size, quality_json, file_name, now),
            )
            .map_err(sqlite_error)?;
        if changed == 0 {
            return Ok(None);
        }
        read_job(&connection, id)
    }

    pub fn fail(&self, id: u64, error: &AppError) -> Result<Option<DownloadJob>, AppError> {
        let id = job_id(id)?;
        let error_json = serde_json::to_string(error)
            .map_err(|_| storage_protocol_error("download_error_serialize_failed"))?;
        let now = now_ms()?;
        let connection = self.database.lock().map_err(storage_error)?;
        let changed = connection
            .execute(
                "UPDATE download_jobs SET state = 'failed', error_json = ?2, updated_at_ms = ?3
                 WHERE id = ?1 AND state = 'downloading'",
                (id, error_json, now),
            )
            .map_err(sqlite_error)?;
        if changed == 0 {
            return Ok(None);
        }
        read_job(&connection, id)
    }

    pub fn recover_interrupted(&self) -> Result<usize, AppError> {
        let now = now_ms()?;
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "UPDATE download_jobs SET state = 'paused', updated_at_ms = ?1
                 WHERE state IN ('queued', 'downloading')",
                [now],
            )
            .map_err(sqlite_error)
    }

    pub fn clear_finished(&self) -> Result<usize, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        connection
            .execute(
                "DELETE FROM download_jobs
                 WHERE state IN ('completed', 'failed', 'cancelled')",
                [],
            )
            .map_err(sqlite_error)
    }

    fn transition(&self, id: u64, sql: &str) -> Result<Option<DownloadJob>, AppError> {
        let id = job_id(id)?;
        let now = now_ms()?;
        let connection = self.database.lock().map_err(storage_error)?;
        let changed = connection.execute(sql, (id, now)).map_err(sqlite_error)?;
        if changed == 0 {
            return Ok(None);
        }
        read_job(&connection, id)
    }
}

struct JobRow {
    id: i64,
    track_json: String,
    requested_quality: String,
    state: String,
    downloaded_bytes: i64,
    total_bytes: Option<i64>,
    quality_json: Option<String>,
    file_name: Option<String>,
    error_json: Option<String>,
    created_at_ms: i64,
    updated_at_ms: i64,
    directory_path: String,
}

impl JobRow {
    fn into_job(self) -> Result<DownloadJob, AppError> {
        let corrupt = || storage_protocol_error("download_job_corrupt");
        let id = u64::try_from(self.id).map_err(|_| corrupt())?;
        let track = serde_json::from_str(&self.track_json).map_err(|_| corrupt())?;
        let requested_quality = parse_requested_quality(&self.requested_quality)
            .ok_or_else(|| storage_protocol_error("download_job_corrupt"))?;
        let state = parse_state(&self.state).ok_or_else(corrupt)?;
        let downloaded_bytes = u64::try_from(self.downloaded_bytes).map_err(|_| corrupt())?;
        let total_bytes = self
            .total_bytes
            .map(u64::try_from)
            .transpose()
            .map_err(|_| corrupt())?;
        let quality = self
            .quality_json
            .map(|value| serde_json::from_str(&value).map_err(|_| corrupt()))
            .transpose()?;
        let error = self
            .error_json
            .map(|value| serde_json::from_str(&value).map_err(|_| corrupt()))
            .transpose()?;
        Ok(DownloadJob {
            id,
            track,
            requested_quality,
            directory: self.directory_path,
            state,
            downloaded_bytes,
            total_bytes,
            quality,
            file_name: self.file_name,
            error,
            created_at_ms: u64::try_from(self.created_at_ms).map_err(|_| corrupt())?,
            updated_at_ms: u64::try_from(self.updated_at_ms).map_err(|_| corrupt())?,
        })
    }
}

fn read_job(connection: &Connection, id: i64) -> Result<Option<DownloadJob>, AppError> {
    connection
        .query_row(
            &format!("SELECT {JOB_COLUMNS} FROM download_jobs WHERE id = ?1"),
            [id],
            read_job_row,
        )
        .optional()
        .map_err(sqlite_error)?
        .map(JobRow::into_job)
        .transpose()
}

fn read_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<JobRow> {
    Ok(JobRow {
        id: row.get(0)?,
        track_json: row.get(1)?,
        requested_quality: row.get(2)?,
        state: row.get(3)?,
        downloaded_bytes: row.get(4)?,
        total_bytes: row.get(5)?,
        quality_json: row.get(6)?,
        file_name: row.get(7)?,
        error_json: row.get(8)?,
        created_at_ms: row.get(9)?,
        updated_at_ms: row.get(10)?,
        directory_path: row.get(11)?,
    })
}

fn requested_quality_name(quality: QualityLevel) -> Result<&'static str, AppError> {
    match quality {
        QualityLevel::Standard => Ok("standard"),
        QualityLevel::High => Ok("high"),
        QualityLevel::Lossless => Ok("lossless"),
        _ => Err(AppError::invalid_input(
            "download quality must be standard, high, or lossless",
        )),
    }
}

fn parse_requested_quality(value: &str) -> Option<QualityLevel> {
    match value {
        "standard" => Some(QualityLevel::Standard),
        "high" => Some(QualityLevel::High),
        "lossless" => Some(QualityLevel::Lossless),
        _ => None,
    }
}

fn parse_state(value: &str) -> Option<DownloadState> {
    match value {
        "queued" => Some(DownloadState::Queued),
        "downloading" => Some(DownloadState::Downloading),
        "paused" => Some(DownloadState::Paused),
        "completed" => Some(DownloadState::Completed),
        "failed" => Some(DownloadState::Failed),
        "cancelled" => Some(DownloadState::Cancelled),
        _ => None,
    }
}

fn job_id(id: u64) -> Result<i64, AppError> {
    i64::try_from(id).map_err(|_| AppError::invalid_input("download job ID is too large"))
}

fn sqlite_u64(value: u64) -> Result<i64, AppError> {
    i64::try_from(value).map_err(|_| AppError::invalid_input("download byte count is too large"))
}

fn now_ms() -> Result<i64, AppError> {
    let value = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(value).map_err(|_| storage_protocol_error("download_timestamp_overflow"))
}

fn download_not_found() -> AppError {
    AppError::new(
        AppErrorKind::NotFound,
        "download_job_not_found",
        "download job was not found",
    )
}

fn storage_error(error: StorageError) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        "download_storage_failed",
        error.to_string(),
    )
}

fn storage_protocol_error(code: &str) -> AppError {
    AppError::new(
        AppErrorKind::Storage,
        code,
        "stored download data is invalid",
    )
}

fn sqlite_error(error: rusqlite::Error) -> AppError {
    storage_error(StorageError::Sqlite(error))
}

#[cfg(test)]
mod tests {
    use crate::domain::{
        model::{ArtistSummary, Availability},
        MusicSource, SourceId, SourceTrackId,
    };

    use super::*;

    fn track(id: &str) -> Track {
        Track {
            id: SourceTrackId::new(MusicSource::Netease, id).expect("track ID"),
            title: "Track".to_string(),
            artists: vec![ArtistSummary {
                id: SourceId::new(MusicSource::Netease, "artist").expect("artist ID"),
                name: "Artist".to_string(),
            }],
            album: None,
            duration_ms: 1_000,
            qualities: Vec::new(),
            availability: Availability::Available,
            introduction: None,
        }
    }

    #[test]
    fn interrupted_jobs_recover_as_paused_with_their_progress() {
        let database = Arc::new(Database::in_memory().expect("database"));
        let store = DownloadStore::new(database);
        let job = store
            .create(track("123"), QualityLevel::Lossless, Path::new("downloads"))
            .expect("create job");
        store.mark_downloading(job.id).expect("start job");
        store.progress(job.id, 4, Some(8)).expect("progress");
        assert_eq!(store.recover_interrupted().expect("recover"), 1);
        let paused = store.get(job.id).expect("paused job");
        assert_eq!(paused.state, DownloadState::Paused);
        assert_eq!(paused.downloaded_bytes, 4);
        store.resume(job.id).expect("resume");
        store.mark_downloading(job.id).expect("restart");
        store
            .fail(
                job.id,
                &AppError::new(AppErrorKind::Timeout, "synthetic", "synthetic"),
            )
            .expect("fail");
        let retried = store.retry(job.id).expect("retry").expect("retried");
        assert_eq!(retried.state, DownloadState::Queued);
        assert_eq!(retried.downloaded_bytes, 4);
        assert!(retried.error.is_none());
        store.pause(job.id).expect("pause queued");
        let cancelled = store.cancel(job.id).expect("cancel").expect("cancelled");
        assert_eq!(cancelled.state, DownloadState::Cancelled);
        assert!(store.resume(job.id).expect("invalid resume").is_none());
    }

    #[test]
    fn completion_records_the_actual_quality_and_is_terminal() {
        let database = Arc::new(Database::in_memory().expect("database"));
        let store = DownloadStore::new(database);
        let job = store
            .create(track("456"), QualityLevel::High, Path::new("downloads"))
            .expect("create job");
        store.mark_downloading(job.id).expect("start job");
        let quality = AudioQuality {
            level: QualityLevel::Standard,
            format: Some("mp3".to_string()),
            bitrate_kbps: Some(320),
            sample_rate_hz: None,
            channels: None,
        };
        let completed = store
            .complete(job.id, 8, &quality, "netease-456-1.mp3")
            .expect("complete")
            .expect("completed job");
        assert_eq!(completed.state, DownloadState::Completed);
        assert_eq!(completed.quality, Some(quality));
        assert_eq!(completed.downloaded_bytes, 8);
        assert!(store.cancel(job.id).expect("invalid cancel").is_none());
        assert_eq!(store.list().expect("list").len(), 1);
    }

    #[test]
    fn directory_setting_roundtrips_and_legacy_jobs_are_backfilled() {
        let database = Arc::new(Database::in_memory().expect("database"));
        let store = DownloadStore::new(database);
        assert_eq!(store.saved_directory().expect("empty setting"), None);
        store
            .save_directory(Path::new("chosen-downloads"))
            .expect("save directory");
        assert_eq!(
            store.saved_directory().expect("saved setting"),
            Some(PathBuf::from("chosen-downloads"))
        );
        let job = store
            .create(track("legacy"), QualityLevel::High, Path::new(""))
            .expect("legacy job");
        assert_eq!(
            store
                .backfill_directories(Path::new("chosen-downloads"))
                .expect("backfill"),
            1
        );
        assert_eq!(
            store.get(job.id).expect("job").directory,
            "chosen-downloads"
        );
        assert_eq!(store.saved_speed_limit().expect("empty speed limit"), None);
        store
            .save_speed_limit(1024 * 1024)
            .expect("save speed limit");
        assert_eq!(
            store.saved_speed_limit().expect("saved speed limit"),
            Some(1024 * 1024)
        );
    }

    #[test]
    fn clearing_finished_jobs_preserves_active_and_paused_jobs() {
        let database = Arc::new(Database::in_memory().expect("database"));
        let store = DownloadStore::new(database);
        let queued = store
            .create(track("queued"), QualityLevel::High, Path::new("downloads"))
            .expect("queued job");
        let paused = store
            .create(track("paused"), QualityLevel::High, Path::new("downloads"))
            .expect("paused job");
        store.pause(paused.id).expect("pause job");
        let completed = store
            .create(
                track("completed"),
                QualityLevel::High,
                Path::new("downloads"),
            )
            .expect("completed job");
        store.mark_downloading(completed.id).expect("start job");
        store
            .complete(
                completed.id,
                8,
                &AudioQuality {
                    level: QualityLevel::High,
                    format: Some("mp3".to_string()),
                    bitrate_kbps: Some(320),
                    sample_rate_hz: None,
                    channels: None,
                },
                "completed.mp3",
            )
            .expect("complete job");
        let failed = store
            .create(track("failed"), QualityLevel::High, Path::new("downloads"))
            .expect("failed job");
        store.mark_downloading(failed.id).expect("start failed job");
        store
            .fail(
                failed.id,
                &AppError::new(AppErrorKind::Timeout, "synthetic", "synthetic"),
            )
            .expect("fail job");
        let cancelled = store
            .create(
                track("cancelled"),
                QualityLevel::High,
                Path::new("downloads"),
            )
            .expect("cancelled job");
        store.cancel(cancelled.id).expect("cancel job");

        assert_eq!(store.clear_finished().expect("clear finished"), 3);
        let remaining = store.list().expect("remaining jobs");
        assert_eq!(
            remaining
                .iter()
                .map(|job| job.id)
                .collect::<std::collections::BTreeSet<_>>(),
            [queued.id, paused.id].into_iter().collect()
        );
    }
}
