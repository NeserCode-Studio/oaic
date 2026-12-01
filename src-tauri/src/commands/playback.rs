use std::sync::Arc;

use serde::Serialize;

use crate::{
    domain::model::{PlaybackMode, QualityLevel, QueueItem, QueueSnapshot, Track},
    playback::{AudioEffectSettings, PlaybackEngine, PlaybackSnapshot},
};

use super::{require_app_window, require_main_window, CommandResult};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshotResponse {
    playback: PlaybackSnapshot,
    queue: QueueSnapshot,
    volume: f32,
}

fn snapshot(engine: &PlaybackEngine) -> PlaybackSnapshotResponse {
    PlaybackSnapshotResponse {
        playback: engine.snapshot(),
        queue: engine.queue_snapshot(),
        volume: engine.volume(),
    }
}

#[tauri::command]
pub fn get_playback_snapshot(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<PlaybackSnapshotResponse> {
    require_app_window(&window)?;
    Ok(snapshot(&engine))
}

#[tauri::command]
pub fn get_queue_snapshot(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<QueueSnapshot> {
    require_app_window(&window)?;
    Ok(engine.queue_snapshot())
}

#[tauri::command]
pub fn play_now(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    track: Track,
    quality: QualityLevel,
) -> CommandResult<u64> {
    require_app_window(&window)?;
    engine.play_now(track, quality)
}

#[tauri::command]
pub fn play_queue_item(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    queue_id: u64,
    quality: QualityLevel,
) -> CommandResult<u64> {
    require_app_window(&window)?;
    engine.play_queue_item(queue_id, quality)
}

#[tauri::command]
pub fn pause_playback(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<PlaybackSnapshot> {
    require_app_window(&window)?;
    engine.pause()
}

#[tauri::command]
pub fn resume_playback(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<PlaybackSnapshot> {
    require_app_window(&window)?;
    engine.resume()
}

#[tauri::command]
pub fn stop_playback(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<PlaybackSnapshot> {
    require_app_window(&window)?;
    engine.stop()
}

#[tauri::command]
pub fn seek_playback(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    position_ms: u64,
) -> CommandResult<u64> {
    require_app_window(&window)?;
    engine.seek(position_ms)
}

#[tauri::command]
pub fn next_track(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    quality: QualityLevel,
) -> CommandResult<Option<u64>> {
    require_app_window(&window)?;
    engine.next(quality)
}

#[tauri::command]
pub fn previous_track(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    quality: QualityLevel,
) -> CommandResult<Option<u64>> {
    require_app_window(&window)?;
    engine.previous(quality)
}

#[tauri::command]
pub fn add_track_to_queue(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    track: Track,
    index: Option<usize>,
) -> CommandResult<QueueItem> {
    require_app_window(&window)?;
    engine.insert_track(track, index)
}

#[tauri::command]
pub fn add_tracks_to_queue(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    tracks: Vec<Track>,
    index: Option<usize>,
) -> CommandResult<Vec<QueueItem>> {
    require_app_window(&window)?;
    engine.insert_tracks(tracks, index)
}

#[tauri::command]
pub fn remove_queue_item(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    queue_id: u64,
) -> CommandResult<QueueSnapshot> {
    require_app_window(&window)?;
    Ok(engine.remove_track(queue_id)?.snapshot)
}

#[tauri::command]
pub fn reorder_queue_item(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    queue_id: u64,
    new_index: usize,
) -> CommandResult<QueueSnapshot> {
    require_app_window(&window)?;
    engine.reorder_track(queue_id, new_index)
}

#[tauri::command]
pub fn clear_playback_queue(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<QueueSnapshot> {
    require_app_window(&window)?;
    engine.clear_queue()
}

#[tauri::command]
pub fn set_playback_mode(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    mode: PlaybackMode,
) -> CommandResult<QueueSnapshot> {
    require_app_window(&window)?;
    engine.set_playback_mode(mode)
}

#[tauri::command]
pub fn set_playback_volume(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    volume: f32,
) -> CommandResult<f32> {
    require_app_window(&window)?;
    engine.set_volume(volume)
}

#[tauri::command]
pub fn get_audio_effect_settings(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<AudioEffectSettings> {
    require_main_window(&window)?;
    Ok(engine.audio_effect_settings())
}

#[tauri::command]
pub fn set_audio_effect_settings(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    settings: AudioEffectSettings,
) -> CommandResult<AudioEffectSettings> {
    require_main_window(&window)?;
    engine.set_audio_effect_settings(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_snapshot_uses_the_frontend_contract() {
        let value = serde_json::to_value(PlaybackSnapshot {
            version: 9,
            state_version: 8,
            command_version: 3,
            state: crate::domain::events::PlaybackState::Playing,
            track: Some(
                crate::domain::SourceTrackId::new(crate::domain::MusicSource::Netease, "42")
                    .expect("track ID"),
            ),
            error: None,
            position_ms: 1_200,
            duration_ms: 10_000,
        })
        .expect("serialize playback snapshot");
        assert_eq!(value["stateVersion"], 8);
        assert_eq!(value["commandVersion"], 3);
        assert_eq!(value["positionMs"], 1_200);
        assert_eq!(value["track"]["nativeId"], "42");
    }
}
