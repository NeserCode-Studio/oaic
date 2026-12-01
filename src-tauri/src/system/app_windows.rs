use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};

use super::paths::PortablePaths;

pub fn create(app: &AppHandle, paths: &PortablePaths) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("oaic")
        .inner_size(800.0, 600.0)
        .min_inner_size(800.0, 600.0)
        .decorations(false)
        .resizable(true)
        .maximizable(true)
        .visible(true)
        .focused(true)
        .data_directory(paths.webview_directory("main"))
        .build()?;

    WebviewWindowBuilder::new(app, "tray", WebviewUrl::App("index.html".into()))
        .title("Tray Menu")
        .inner_size(300.0, 320.0)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .skip_taskbar(true)
        .disable_drag_drop_handler()
        .visible(false)
        .shadow(true)
        .data_directory(paths.webview_directory("tray"))
        .build()?;

    Ok(())
}
