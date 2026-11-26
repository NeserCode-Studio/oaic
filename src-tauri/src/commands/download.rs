use std::sync::Arc;

use crate::{
    domain::model::{DownloadJob, DownloadSettings, QualityLevel, Track},
    downloads::DownloadManager,
};

use super::{require_main_window, CommandResult};

#[tauri::command]
pub fn get_download_settings(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
) -> CommandResult<DownloadSettings> {
    require_main_window(&window)?;
    downloads.settings()
}

#[tauri::command]
pub fn choose_download_directory(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
) -> CommandResult<DownloadSettings> {
    require_main_window(&window)?;
    downloads.choose_directory()
}

#[tauri::command]
pub fn set_download_speed_limit(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    bytes_per_second: u64,
) -> CommandResult<DownloadSettings> {
    require_main_window(&window)?;
    downloads.set_speed_limit(bytes_per_second)
}

#[tauri::command]
pub fn open_download_directory(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
) -> CommandResult<()> {
    require_main_window(&window)?;
    downloads.open_default_directory()
}

#[tauri::command]
pub fn open_download_location(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    id: u64,
) -> CommandResult<()> {
    require_main_window(&window)?;
    downloads.open_location(id)
}

#[tauri::command]
pub fn list_downloads(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
) -> CommandResult<Vec<DownloadJob>> {
    require_main_window(&window)?;
    downloads.list()
}

#[tauri::command]
pub fn clear_finished_downloads(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
) -> CommandResult<usize> {
    require_main_window(&window)?;
    downloads.clear_finished()
}

#[tauri::command]
pub fn start_download(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    track: Track,
    quality: QualityLevel,
) -> CommandResult<DownloadJob> {
    require_main_window(&window)?;
    downloads.start(track, quality)
}

#[tauri::command]
pub fn pause_download(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    id: u64,
) -> CommandResult<DownloadJob> {
    require_main_window(&window)?;
    downloads.pause(id)
}

#[tauri::command]
pub fn resume_download(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    id: u64,
) -> CommandResult<DownloadJob> {
    require_main_window(&window)?;
    downloads.resume(id)
}

#[tauri::command]
pub fn retry_download(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    id: u64,
) -> CommandResult<DownloadJob> {
    require_main_window(&window)?;
    downloads.retry(id)
}

#[tauri::command]
pub fn cancel_download(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    id: u64,
) -> CommandResult<DownloadJob> {
    require_main_window(&window)?;
    downloads.cancel(id)
}
