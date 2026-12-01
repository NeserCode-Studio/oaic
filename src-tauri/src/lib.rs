use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use tauri::{
    image::Image,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager, Position, Size,
};

use access::TrackAccessService;
use diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger};
use domain::{
    events::{
        PlaybackState, DOWNLOAD_PROGRESS_EVENT, PLAYBACK_PROGRESS_EVENT, PLAYBACK_SPECTRUM_EVENT,
        PLAYBACK_STATE_EVENT, QUEUE_CHANGED_EVENT,
    },
    AppError, AppErrorKind, SourceTrackId,
};
use downloads::DownloadManager;
use library::LibraryService;
use matching::TrackMatchService;
use playback::PlaybackEngine;
use providers::netease::NeteaseQrController;
use providers::{media_fetch::MediaFetchService, CatalogService, MediaResolutionService};
use security::session::AccountSessionStore;
use storage::{
    Database, FileCache, GlobalShortcutStore, RecentlyPlayedStore, DEFAULT_CACHE_CAPACITY_BYTES,
};
use system::{hotkeys::GlobalShortcutService, smtc::SmtcController};
use tauri_plugin_opener::OpenerExt;

pub mod access;
pub mod commands;
pub mod diagnostics;
pub mod domain;
pub mod downloads;
pub mod evidence;
pub mod library;
pub mod matching;
pub mod mcp;
pub mod playback;
pub mod providers;
pub mod security;
pub mod storage;
pub mod system;

const EXTERNAL_LINK_HOSTS: &[&str] = &[
    "ahooks.js.org",
    "react.dev",
    "reactrouter.com",
    "tailwindcss.com",
    "tauri.app",
    "typescriptlang.org",
    "ui.shadcn.com",
    "vite.dev",
    "zod.dev",
];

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
    #[cfg(debug_assertions)]
    {
        window.open_devtools();
        Ok(())
    }
    #[cfg(not(debug_assertions))]
    {
        Err("devtools are unavailable in release builds".to_string())
    }
}

#[tauri::command]
fn open_external_url(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    url: String,
) -> commands::CommandResult<()> {
    commands::require_main_window(&window)?;
    let url = validate_external_url(&url)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| {
            AppError::new(
                AppErrorKind::Unavailable,
                "external_url_open_failed",
                "the external link could not be opened",
            )
        })
}

fn validate_external_url(value: &str) -> commands::CommandResult<reqwest::Url> {
    let invalid = || AppError::invalid_input("external URL is not in the documentation allowlist");
    if value.len() > 2048 {
        return Err(invalid());
    }
    let url = reqwest::Url::parse(value).map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(&invalid)?;
    if url.scheme() != "https"
        || !EXTERNAL_LINK_HOSTS.contains(&host)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
    {
        return Err(invalid());
    }
    Ok(url)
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
    let context = tauri::generate_context!();
    #[cfg(windows)]
    let app_id_result =
        system::app_identity::set_process_app_user_model_id(&context.config().identifier);

    tauri::Builder::default()
        .manage(Arc::<NeteaseQrController>::default())
        .setup(move |app| {
            let mut startup = system::performance::StartupProfiler::new();
            let log_directory = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/logs")
            } else {
                app.path().app_data_dir()?.join("logs")
            };
            let runtime_logger = RuntimeLogger::new(log_directory)?;
            let _ = runtime_logger.info("app", "application started");
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "runtime_logger");
            let runtime_logger = Arc::new(runtime_logger);
            #[cfg(windows)]
            if let Err(error) = app_id_result {
                let _ = runtime_logger.record(LogRecord::new(
                    LogLevel::Warn,
                    "system.app_identity",
                    format!("process app user model id could not be set: {error}"),
                ));
            }
            let cache_directory = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/cache")
            } else {
                app.path().app_data_dir()?.join("cache")
            };
            let cache = Arc::new(FileCache::open(
                cache_directory.clone(),
                DEFAULT_CACHE_CAPACITY_BYTES,
            )?);
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "file_cache");
            let session_root = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/session-vault")
            } else {
                app.path().app_data_dir()?.join("session-vault")
            };
            let session_store = match AccountSessionStore::new(&session_root) {
                Ok(store) => Some(store),
                Err(error) => {
                    let _ = runtime_logger.info(
                        "media.resolution",
                        &format!("account session store was not opened: {error}"),
                    );
                    None
                }
            };
            let qq_session = session_store.as_ref().and_then(|store| {
                store.load("qq").unwrap_or_else(|error| {
                    let _ = runtime_logger.info(
                        "media.resolution",
                        &format!("QQ session was not loaded: {error}"),
                    );
                    None
                })
            });
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "sessions");
            let media_service = Arc::new(MediaResolutionService::new(
                Some(Arc::clone(&runtime_logger)),
                qq_session,
                session_store.clone(),
            )?);
            system::performance::log_startup_stage(
                &runtime_logger,
                &mut startup,
                "media_resolution",
            );
            let media_fetcher = Arc::new(MediaFetchService::new(
                cache_directory,
                Some(Arc::clone(&runtime_logger)),
            )?);
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "media_fetcher");
            let catalog = Arc::new(CatalogService::new(
                Arc::clone(&runtime_logger),
                Arc::clone(&cache),
            )?);
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "catalog");
            let database_path = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/data/oaic.db")
            } else {
                app.path().app_data_dir()?.join("oaic.db")
            };
            let database = Arc::new(Database::open(database_path).map_err(|error| {
                let _ = runtime_logger.info("playback", "playback database could not be opened");
                error.to_string()
            })?);
            let recent_plays = Arc::new(RecentlyPlayedStore::new(Arc::clone(&database)));
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "database");
            let playback = Arc::new(PlaybackEngine::new(
                Arc::clone(&media_service),
                Arc::clone(&media_fetcher),
                Arc::clone(&database),
            )?);
            system::performance::log_startup_stage(
                &runtime_logger,
                &mut startup,
                "playback_engine",
            );
            let main_window = app
                .get_webview_window("main")
                .ok_or("the main window is unavailable")?;
            let smtc = system::initialize_optional(
                &runtime_logger,
                "system.smtc",
                "system media controls are unavailable",
                || {
                    let hwnd = main_window.hwnd().map_err(|error| error.to_string())?;
                    SmtcController::new(
                        hwnd,
                        Arc::downgrade(&playback),
                        Arc::clone(&runtime_logger),
                        Arc::clone(&catalog),
                        app.handle().clone(),
                    )
                    .map_err(|error| error.to_string())
                },
            )
            .map(Arc::new);
            if let Some(smtc) = &smtc {
                let _ = smtc.update(&playback.snapshot(), &playback.queue_snapshot(), true);
            }
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "smtc");

            let shortcuts = Arc::new(GlobalShortcutService::new(
                GlobalShortcutStore::new(Arc::clone(&database)),
                Arc::clone(&playback),
                Arc::clone(&runtime_logger),
            )?);
            app.manage(Arc::clone(&shortcuts));
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "shortcuts");

            let event_app = app.handle().clone();
            let event_engine = Arc::downgrade(&playback);
            let event_smtc = smtc.clone();
            let event_logger = Arc::clone(&runtime_logger);
            let event_history = Arc::clone(&recent_plays);
            let playback_timings = Arc::new(Mutex::new(
                system::performance::PlaybackLatencyTracker::default(),
            ));
            let last_recorded_play = Arc::new(Mutex::new(None::<(SourceTrackId, u64)>));
            playback.set_event_sink(Arc::new(move |event| {
                let sample = playback_timings
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .observe(event.payload.state, Instant::now());
                if let Some(sample) = sample {
                    system::performance::log_playback_latency(&event_logger, sample);
                }
                if event.payload.state == PlaybackState::Playing {
                    if let (Some(engine), Some(track_id)) =
                        (event_engine.upgrade(), event.payload.track.as_ref())
                    {
                        let play_key = (track_id.clone(), engine.snapshot().command_version);
                        let should_record = {
                            let mut previous = last_recorded_play
                                .lock()
                                .unwrap_or_else(|error| error.into_inner());
                            if previous.as_ref() == Some(&play_key) {
                                false
                            } else {
                                *previous = Some(play_key);
                                true
                            }
                        };
                        if should_record {
                            let track =
                                engine.queue_snapshot().items.into_iter().find_map(|item| {
                                    (item.track.id.source == track_id.source
                                        && item.track.id.native_id == track_id.native_id)
                                        .then_some(item.track)
                                });
                            if let Some(track) = track {
                                if let Err(error) = event_history.record(&track) {
                                    let _ = event_logger.record(LogRecord::new(
                                        LogLevel::Warn,
                                        "playback.history",
                                        format!(
                                            "recent playback record could not be stored: {}",
                                            error.code
                                        ),
                                    ));
                                }
                            }
                        }
                    }
                }
                let _ = event_app.emit(PLAYBACK_STATE_EVENT, event);
                if let (Some(smtc), Some(engine)) = (&event_smtc, event_engine.upgrade()) {
                    let playback = engine.snapshot();
                    let queue = engine.queue_snapshot();
                    let _ = smtc.update(&playback, &queue, true);
                }
            }));
            let event_app = app.handle().clone();
            let progress_engine = Arc::downgrade(&playback);
            let progress_smtc = smtc.clone();
            playback.set_progress_sink(Arc::new(move |event| {
                let _ = event_app.emit(PLAYBACK_PROGRESS_EVENT, event);
                if let (Some(smtc), Some(engine)) = (&progress_smtc, progress_engine.upgrade()) {
                    let playback = engine.snapshot();
                    let queue = engine.queue_snapshot();
                    let _ = smtc.update(&playback, &queue, false);
                }
            }));
            let event_app = app.handle().clone();
            playback.set_spectrum_sink(Arc::new(move |event| {
                let _ = event_app.emit(PLAYBACK_SPECTRUM_EVENT, event);
            }));
            let event_app = app.handle().clone();
            playback.set_queue_event_sink(Arc::new(move |event| {
                let _ = event_app.emit(QUEUE_CHANGED_EVENT, event);
            }));
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "event_sinks");
            let download_root = if cfg!(debug_assertions) {
                commands::project_root().join(".agent/downloads")
            } else {
                app.path().app_data_dir()?.join("downloads")
            };
            let downloads = DownloadManager::new(
                Arc::clone(&media_service),
                Arc::clone(&media_fetcher),
                Arc::clone(&database),
                download_root,
            )?;
            let event_app = app.handle().clone();
            downloads.set_event_sink(Arc::new(move |event| {
                let _ = event_app.emit(DOWNLOAD_PROGRESS_EVENT, event);
            }));
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "downloads");
            app.manage(Arc::clone(&catalog));
            app.manage(Arc::new(TrackAccessService::new(
                Arc::clone(&catalog),
                session_store.clone(),
            )));
            app.manage(Arc::new(TrackMatchService::new(
                catalog,
                Arc::clone(&database),
            )));
            app.manage(media_service);
            app.manage(media_fetcher);
            app.manage(playback);
            app.manage(downloads);
            app.manage(recent_plays);
            app.manage(Arc::new(LibraryService::new(
                Arc::clone(&runtime_logger),
                database,
                session_store,
            )?));
            app.manage(cache);
            app.manage(Arc::<commands::catalog::SearchRequests>::default());
            app.manage(Arc::clone(&runtime_logger));
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "services");

            let icon = Image::from_bytes(include_bytes!("../icons/32x32.png"))
                .expect("Failed to load tray icon");

            let _tray = system::initialize_optional(
                &runtime_logger,
                "system.tray",
                "the tray icon is unavailable",
                || {
                    TrayIconBuilder::new()
                        .icon(icon)
                        .tooltip("oaic")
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
                        .build(app)
                },
            );
            system::performance::log_startup_stage(&runtime_logger, &mut startup, "tray");
            system::performance::log_startup_complete(&runtime_logger, &startup);
            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            greet,
            open_devtools,
            open_external_url,
            commands::access::get_track_access,
            commands::auth::start_netease_qr_login,
            commands::auth::cancel_netease_qr_login,
            commands::auth::netease_qr_login_status,
            commands::auth::send_netease_sms_code,
            commands::auth::login_netease_with_sms,
            commands::auth::netease_account_status,
            commands::auth::logout_netease_account,
            commands::cache::get_cache_stats,
            commands::cache::clear_metadata_cache,
            commands::cache::clear_audio_cache,
            commands::diagnostics::get_log_settings,
            commands::diagnostics::set_runtime_log_level,
            commands::diagnostics::read_runtime_logs,
            commands::download::list_downloads,
            commands::download::clear_finished_downloads,
            commands::download::get_download_settings,
            commands::download::choose_download_directory,
            commands::download::set_download_directory,
            commands::download::set_download_speed_limit,
            commands::download::open_download_directory,
            commands::download::open_download_location,
            commands::download::start_download,
            commands::settings::export_settings_json,
            commands::download::pause_download,
            commands::download::resume_download,
            commands::download::retry_download,
            commands::download::cancel_download,
            commands::catalog::search_music,
            commands::catalog::cancel_search,
            commands::catalog::get_track,
            commands::catalog::get_artist,
            commands::catalog::get_album,
            commands::catalog::get_playlist,
            commands::catalog::get_lyrics,
            commands::catalog::get_cover,
            commands::catalog::get_provider_descriptors,
            commands::catalog::get_track_comments,
            commands::catalog::get_track_mv,
            commands::catalog::get_radio,
            commands::catalog::get_recommendations,
            commands::library::get_user_profile,
            commands::library::get_user_playlists,
            commands::library::get_favorite_tracks,
            commands::library::get_play_history,
            commands::library::list_recent_plays,
            commands::library::list_local_playlists,
            commands::library::create_local_playlist,
            commands::library::rename_local_playlist,
            commands::library::delete_local_playlist,
            commands::library::get_local_playlist,
            commands::library::add_tracks_to_local_playlist,
            commands::library::remove_local_playlist_track,
            commands::library::reorder_local_playlist_track,
            commands::library::save_queue_to_local_playlist,
            commands::library::get_local_collection_favorite,
            commands::library::set_local_collection_favorite,
            commands::library::list_local_collection_favorites,
            commands::library::export_library_json,
            commands::library::import_library_json,
            commands::matching::find_track_matches,
            commands::matching::get_track_links,
            commands::matching::confirm_track_match,
            commands::matching::remove_track_match,
            commands::playback::get_playback_snapshot,
            commands::playback::get_queue_snapshot,
            commands::playback::play_now,
            commands::playback::play_queue_item,
            commands::playback::pause_playback,
            commands::playback::resume_playback,
            commands::playback::stop_playback,
            commands::playback::seek_playback,
            commands::playback::next_track,
            commands::playback::previous_track,
            commands::playback::add_track_to_queue,
            commands::playback::add_tracks_to_queue,
            commands::playback::remove_queue_item,
            commands::playback::reorder_queue_item,
            commands::playback::clear_playback_queue,
            commands::playback::set_playback_mode,
            commands::playback::set_playback_volume,
            commands::playback::get_audio_effect_settings,
            commands::playback::set_audio_effect_settings,
            commands::system::get_global_shortcut_settings,
            commands::system::set_global_shortcut_settings
        ])
        .run(context)
        .expect("error while running tauri application");
}

#[cfg(test)]
mod external_link_tests {
    use super::validate_external_url;

    #[test]
    fn external_links_are_https_and_exactly_allowlisted() {
        assert!(validate_external_url("https://tauri.app/").is_ok());
        assert!(validate_external_url("https://vite.dev/guide/").is_ok());

        for invalid in [
            "http://tauri.app/",
            "https://example.com/",
            "https://tauri.app.example.com/",
            "https://user@tauri.app/",
            "https://tauri.app:8443/",
            "file:///C:/Windows/System32/calc.exe",
        ] {
            assert!(validate_external_url(invalid).is_err(), "{invalid}");
        }
    }
}
