use std::sync::Arc;

use super::{require_main_window, CommandResult};
use crate::diagnostics::logging::{LogLevel, LogPage, LogQuery, LogSettings, RuntimeLogger};
use crate::domain::AppError;

#[tauri::command]
pub fn get_log_settings(
    window: tauri::WebviewWindow,
    logger: tauri::State<'_, Arc<RuntimeLogger>>,
) -> CommandResult<LogSettings> {
    require_main_window(&window)?;
    Ok(logger.settings())
}

#[tauri::command]
pub fn set_runtime_log_level(
    window: tauri::WebviewWindow,
    logger: tauri::State<'_, Arc<RuntimeLogger>>,
    level: LogLevel,
) -> CommandResult<LogSettings> {
    require_main_window(&window)?;
    logger
        .set_level(level)
        .map_err(|_| AppError::storage("cannot save runtime log settings"))
}

#[tauri::command]
pub async fn read_runtime_logs(
    window: tauri::WebviewWindow,
    logger: tauri::State<'_, Arc<RuntimeLogger>>,
    query: LogQuery,
) -> CommandResult<LogPage> {
    require_main_window(&window)?;
    let logger = logger.inner().clone();
    tauri::async_runtime::spawn_blocking(move || logger.read(query))
        .await
        .map_err(|error| AppError::internal(format!("runtime log task failed: {error}")))?
        .map_err(|_| AppError::storage("cannot read runtime logs"))
}
