use std::{path::PathBuf, sync::Arc};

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
pub fn set_download_directory(
    window: tauri::WebviewWindow,
    downloads: tauri::State<'_, Arc<DownloadManager>>,
    directory: String,
) -> CommandResult<DownloadSettings> {
    require_main_window(&window)?;
    downloads.set_directory(existing_download_directory(directory)?)
}

fn existing_download_directory(directory: String) -> CommandResult<PathBuf> {
    let path = PathBuf::from(directory);
    if !path.is_absolute() || !path.is_dir() {
        return Err(crate::domain::AppError::invalid_input(
            "the imported download directory must already exist",
        ));
    }
    Ok(path)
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

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, process};

    use super::*;

    fn test_directory(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join(".agent/tmp/download-command-tests")
            .join(format!("{name}-{}", process::id()))
    }

    #[test]
    fn imported_download_directory_must_already_exist() {
        let directory = test_directory("existing");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("create test directory");

        let existing = existing_download_directory(directory.to_string_lossy().into_owned())
            .expect("existing directory accepted");
        assert_eq!(existing, directory);

        let missing = test_directory("missing");
        let error = existing_download_directory(missing.to_string_lossy().into_owned())
            .expect_err("missing directory rejected");
        assert_eq!(error.kind, crate::domain::AppErrorKind::InvalidInput);

        let _ = fs::remove_dir_all(&directory);
    }
}
