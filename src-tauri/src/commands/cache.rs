use std::sync::Arc;

use serde::Serialize;

use crate::{
    playback::PlaybackEngine,
    storage::{CacheStats, FileCache},
};

use super::{require_main_window, CommandResult};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheOverview {
    pub metadata: CacheStats,
    pub audio: CacheStats,
}

#[tauri::command]
pub fn get_cache_stats(
    window: tauri::WebviewWindow,
    cache: tauri::State<'_, Arc<FileCache>>,
    playback: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<CacheOverview> {
    require_main_window(&window)?;
    Ok(CacheOverview {
        metadata: cache.stats()?,
        audio: playback.audio_cache_stats()?,
    })
}

#[tauri::command]
pub fn clear_metadata_cache(
    window: tauri::WebviewWindow,
    cache: tauri::State<'_, Arc<FileCache>>,
) -> CommandResult<CacheStats> {
    require_main_window(&window)?;
    cache.clear()?;
    Ok(cache.stats()?)
}

#[tauri::command]
pub fn clear_audio_cache(
    window: tauri::WebviewWindow,
    playback: tauri::State<'_, Arc<PlaybackEngine>>,
) -> CommandResult<CacheStats> {
    require_main_window(&window)?;
    playback.clear_unused_audio_cache()
}
