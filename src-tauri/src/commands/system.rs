use std::sync::Arc;

use crate::system::hotkeys::{GlobalShortcutService, GlobalShortcutSettings};

use super::{require_main_window, CommandResult};

#[tauri::command]
pub fn get_global_shortcut_settings(
    window: tauri::WebviewWindow,
    shortcuts: tauri::State<'_, Arc<GlobalShortcutService>>,
) -> CommandResult<GlobalShortcutSettings> {
    require_main_window(&window)?;
    Ok(shortcuts.settings())
}

#[tauri::command]
pub fn set_global_shortcut_settings(
    window: tauri::WebviewWindow,
    shortcuts: tauri::State<'_, Arc<GlobalShortcutService>>,
    settings: GlobalShortcutSettings,
) -> CommandResult<GlobalShortcutSettings> {
    require_main_window(&window)?;
    shortcuts.update(settings)
}
