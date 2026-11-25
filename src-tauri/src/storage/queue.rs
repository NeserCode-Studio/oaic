use std::{collections::HashSet, sync::Arc};

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::domain::{
    model::{PlaybackMode, QueueItemState, QueueSnapshot},
    AppError,
};

use super::{Database, StorageError};

pub struct PlaybackQueueStore {
    database: Arc<Database>,
}

#[derive(Serialize, Deserialize)]
struct QueueJson {
    revision: u64,
    next_queue_id: u64,
    items: Vec<crate::domain::model::QueueItem>,
}

impl PlaybackQueueStore {
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    pub fn load(&self) -> Result<QueueSnapshot, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let row = connection
            .query_row(
                "SELECT queue_json, current_index, position_ms, mode
                 FROM playback_state WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(storage_error)?;
        let Some((json, current_index, position_ms, mode)) = row else {
            return Ok(QueueSnapshot::default());
        };
        let mut queue = serde_json::from_str::<QueueJson>(&json)
            .map_err(|_| storage_protocol_error("playback_queue_corrupt"))?;
        let current_index = current_index
            .map(|index| usize::try_from(index).map_err(|_| invalid_queue()))
            .transpose()?
            .filter(|index| *index < queue.items.len());
        let next_queue_id = queue
            .items
            .iter()
            .map(|item| item.queue_id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        if queue.next_queue_id < next_queue_id || queue.next_queue_id == 0 {
            queue.next_queue_id = next_queue_id;
        }
        for item in &mut queue.items {
            item.state = QueueItemState::Pending;
        }
        let snapshot = QueueSnapshot {
            revision: queue.revision,
            items: queue.items,
            current_index,
            position_ms: u64::try_from(position_ms).map_err(|_| invalid_queue())?,
            mode: parse_mode(&mode)?,
            next_queue_id: queue.next_queue_id,
        };
        validate_snapshot(&snapshot)?;
        Ok(snapshot)
    }

    pub fn save(&self, snapshot: &QueueSnapshot) -> Result<(), AppError> {
        validate_snapshot(snapshot)?;
        let json = serde_json::to_string(&QueueJson {
            revision: snapshot.revision,
            next_queue_id: snapshot.next_queue_id,
            items: snapshot.items.clone(),
        })
        .map_err(|_| storage_protocol_error("playback_queue_serialize_failed"))?;
        let current_index = snapshot
            .current_index
            .map(|index| i64::try_from(index).map_err(|_| invalid_queue()))
            .transpose()?;
        let position_ms = i64::try_from(snapshot.position_ms).map_err(|_| invalid_queue())?;
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(storage_error)?;
        transaction
            .execute(
                "INSERT INTO playback_state
                 (id, queue_json, current_index, position_ms, mode, volume, saved_at_ms)
                 VALUES (1, ?1, ?2, ?3, ?4, 1.0, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                     queue_json = excluded.queue_json,
                     current_index = excluded.current_index,
                     position_ms = excluded.position_ms,
                     mode = excluded.mode,
                     saved_at_ms = excluded.saved_at_ms",
                (
                    json,
                    current_index,
                    position_ms,
                    mode_name(snapshot.mode),
                    crate::providers::media::now_ms() as i64,
                ),
            )
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)
    }

    pub fn load_volume(&self) -> Result<Option<f32>, AppError> {
        let connection = self.database.lock().map_err(storage_error)?;
        let volume = connection
            .query_row(
                "SELECT volume FROM playback_state WHERE id = 1",
                [],
                |row| row.get::<_, f64>(0),
            )
            .optional()
            .map_err(storage_error)?;
        volume
            .map(|volume| {
                let volume = volume as f32;
                if volume.is_finite() && (0.0..=1.0).contains(&volume) {
                    Ok(volume)
                } else {
                    Err(storage_protocol_error("playback_volume_invalid"))
                }
            })
            .transpose()
    }

    pub fn save_volume(&self, volume: f32) -> Result<(), AppError> {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(AppError::invalid_input(
                "playback volume must be between 0 and 1",
            ));
        }
        let mut connection = self.database.lock().map_err(storage_error)?;
        let transaction = connection.transaction().map_err(storage_error)?;
        transaction
            .execute(
                "INSERT INTO playback_state
                 (id, queue_json, current_index, position_ms, mode, volume, saved_at_ms)
                 VALUES (1, ?1, NULL, 0, 'sequential', ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET
                    volume = excluded.volume,
                    saved_at_ms = excluded.saved_at_ms",
                (
                    r#"{"revision":0,"nextQueueId":1,"items":[]}"#,
                    f64::from(volume),
                    crate::providers::media::now_ms() as i64,
                ),
            )
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)
    }
}

fn validate_snapshot(snapshot: &QueueSnapshot) -> Result<(), AppError> {
    let mut queue_ids = HashSet::with_capacity(snapshot.items.len());
    if snapshot
        .current_index
        .is_some_and(|index| index >= snapshot.items.len())
        || snapshot.next_queue_id == 0
        || snapshot.items.iter().any(|item| {
            item.queue_id == 0
                || item.queue_id >= snapshot.next_queue_id
                || !queue_ids.insert(item.queue_id)
        })
    {
        return Err(invalid_queue());
    }
    Ok(())
}

fn parse_mode(mode: &str) -> Result<PlaybackMode, AppError> {
    match mode {
        "sequential" => Ok(PlaybackMode::Sequential),
        "loop" => Ok(PlaybackMode::Loop),
        "repeat_one" => Ok(PlaybackMode::RepeatOne),
        "shuffle" => Ok(PlaybackMode::Shuffle),
        _ => Err(invalid_queue()),
    }
}

fn mode_name(mode: PlaybackMode) -> &'static str {
    match mode {
        PlaybackMode::Sequential => "sequential",
        PlaybackMode::Loop => "loop",
        PlaybackMode::RepeatOne => "repeat_one",
        PlaybackMode::Shuffle => "shuffle",
    }
}

fn invalid_queue() -> AppError {
    storage_protocol_error("playback_queue_invalid")
}

fn storage_protocol_error(code: &str) -> AppError {
    AppError::new(
        crate::domain::AppErrorKind::Storage,
        code,
        "stored playback queue is invalid",
    )
}

fn storage_error(error: impl Into<StorageError>) -> AppError {
    let _ = error.into();
    AppError::storage("playback queue storage operation failed")
}
