use std::sync::Arc;

use tauri::{
    image::Image,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager, Position, Size,
};

use diagnostics::logging::RuntimeLogger;
use providers::netease::NeteaseQrController;
use providers::{media_fetch::MediaFetchService, CatalogService, MediaResolutionService};
use security::session::AccountSessionStore;
use storage::{FileCache, DEFAULT_CACHE_CAPACITY_BYTES};

pub mod commands;
pub mod diagnostics;
pub mod domain;
pub mod evidence;
pub mod mcp;
pub mod providers;
pub mod security;
pub mod storage;

#[tauri::command]
fn greet(window: tauri::WebviewWindow, name: &str) -> Result<String, String> {
    require_app_window(&window)?;
    Ok(format!("Hello, {}! You've been greeted from Rust!", name))
}

#[tauri::command]
fn open_devtools(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("devtools are restricted to the main window".to_string());
    }
    window.open_devtools();
    Ok(())
}

fn require_app_window(window: &tauri::WebviewWindow) -> Result<(), String> {
    if matches!(window.label(), "main" | "tray") {
        Ok(())
    } else {
        Err("this command is unavailable in remote login windows".to_string())
    }
}

/// 左键点击托盘图标：显隐主窗口。
///
/// 注意：最小化的窗口 `is_visible()` 仍返回 true，只看可见性会导致
/// 「最小化 → 点托盘 → 仍然最小化」的死循环。必须同时判断最小化状态：
/// - 可见且未最小化 → 隐藏（相当于收起到托盘）
/// - 不可见 或 已最小化 → 取消最小化 + 显示 + 聚焦
fn toggle_main_window(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let is_visible = window.is_visible().unwrap_or(false);
    let is_minimized = window.is_minimized().unwrap_or(false);

    if is_visible && !is_minimized {
        let _ = window.hide();
    } else {
        // 先恢复再显示，否则窗口会停留在任务栏最小化态
        if is_minimized {
            let _ = window.unminimize();
        }
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Arc::<NeteaseQrController>::default())
        .setup(|app| {
            let log_directory = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/logs")
            } else {
                app.path().app_data_dir()?.join("logs")
            };
            let runtime_logger = RuntimeLogger::new(log_directory)?;
            let _ = runtime_logger.info("app", "application started");
            let runtime_logger = Arc::new(runtime_logger);
            let cache_directory = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/cache")
            } else {
                app.path().app_data_dir()?.join("cache")
            };
            let cache = Arc::new(FileCache::open(
                cache_directory.clone(),
                DEFAULT_CACHE_CAPACITY_BYTES,
            )?);
            let session_root = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/session-vault")
            } else {
                app.path().app_data_dir()?.join("session-vault")
            };
            let qq_session =
                match AccountSessionStore::new(&session_root).map_err(|error| error.to_string()) {
                    Ok(store) => store
                        .load("qq")
                        .map_err(|error| error.to_string())
                        .unwrap_or_else(|error| {
                            let _ = runtime_logger.info(
                                "media.resolution",
                                &format!("QQ session was not loaded: {error}"),
                            );
                            None
                        }),
                    Err(error) => {
                        let _ = runtime_logger.info(
                            "media.resolution",
                            &format!("QQ session store was not opened: {error}"),
                        );
                        None
                    }
                };
            let media_service =
                MediaResolutionService::new(Some(Arc::clone(&runtime_logger)), qq_session)?;
            let media_fetcher =
                MediaFetchService::new(cache_directory, Some(Arc::clone(&runtime_logger)))?;
            app.manage(Arc::new(CatalogService::new(
                Arc::clone(&runtime_logger),
                Arc::clone(&cache),
            )?));
            app.manage(Arc::new(media_service));
            app.manage(Arc::new(media_fetcher));
            app.manage(cache);
            app.manage(Arc::<commands::catalog::SearchRequests>::default());
            app.manage(runtime_logger);

            let icon = Image::from_bytes(include_bytes!("../icons/32x32.png"))
                .expect("Failed to load tray icon");

            TrayIconBuilder::new()
                .icon(icon)
                .tooltip("App Template")
                .on_tray_icon_event(|tray, event| {
                    let (rx, ry, rw, is_right) = match event {
                        TrayIconEvent::Click {
                            button,
                            button_state: MouseButtonState::Up,
                            rect,
                            ..
                        } => {
                            let (rx, ry) = match &rect.position {
                                Position::Physical(p) => (p.x as f64, p.y as f64),
                                Position::Logical(p) => (p.x, p.y),
                            };
                            let rw = match &rect.size {
                                Size::Physical(s) => s.width as f64,
                                Size::Logical(s) => s.width,
                            };
                            (rx, ry, rw, matches!(button, MouseButton::Right))
                        }
                        _ => return,
                    };

                    if is_right {
                        if let Some(window) = tray.app_handle().get_webview_window("main") {
                            let _ = window.emit(
                                "tray-popup",
                                serde_json::json!({
                                    "x": (rx + rw / 2.0) as i32,
                                    "y": ry as i32,
                                }),
                            );
                        }
                    } else {
                        toggle_main_window(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            greet,
            open_devtools,
            commands::auth::start_netease_qr_login,
            commands::auth::cancel_netease_qr_login,
            commands::auth::netease_qr_login_status,
            commands::auth::send_netease_sms_code,
            commands::auth::login_netease_with_sms,
            commands::auth::netease_account_status,
            commands::auth::logout_netease_account,
            commands::diagnostics::get_log_settings,
            commands::diagnostics::set_runtime_log_level,
            commands::diagnostics::read_runtime_logs,
            commands::catalog::search_music,
            commands::catalog::cancel_search,
            commands::catalog::get_track,
            commands::catalog::get_artist,
            commands::catalog::get_album,
            commands::catalog::get_playlist,
            commands::catalog::get_lyrics,
            commands::catalog::get_cover
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
