use std::path::PathBuf;
use std::sync::Arc;

use tauri::Manager;

use super::{project_root, require_main_window, CommandResult};
use crate::domain::{AppError, AppErrorKind, MusicSource};
use crate::providers::netease::{self, NeteaseQrController, NeteaseQrStatus};
use crate::security::session::{AccountSessionStore, LocalSessionStatus};

#[tauri::command]
pub async fn start_netease_qr_login(
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Arc<NeteaseQrController>>,
) -> CommandResult<netease::NeteaseQrChallenge> {
    require_main_window(&window)?;
    let controller = controller.inner().clone();
    let (store, evidence_root) = netease_roots(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || {
        netease::start_qr_login(&controller, store, evidence_root)
    })
    .await
    .map_err(|error| AppError::internal(format!("Netease QR task failed: {error}")))?
    .map_err(netease_error)
}

#[tauri::command]
pub fn cancel_netease_qr_login(
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Arc<NeteaseQrController>>,
) -> CommandResult<NeteaseQrStatus> {
    require_main_window(&window)?;
    Ok(netease::cancel_qr_login(controller.inner()))
}

#[tauri::command]
pub fn netease_qr_login_status(
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Arc<NeteaseQrController>>,
) -> CommandResult<NeteaseQrStatus> {
    require_main_window(&window)?;
    Ok(netease::qr_login_status(controller.inner()))
}

#[tauri::command]
pub async fn send_netease_sms_code(
    window: tauri::WebviewWindow,
    phone: String,
    country_code: String,
) -> CommandResult<netease::NeteaseSmsActionResult> {
    require_main_window(&window)?;
    let (store, evidence_root) = netease_roots(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || {
        netease::send_sms_code(store, evidence_root, &phone, &country_code)
    })
    .await
    .map_err(|error| AppError::internal(format!("Netease SMS task failed: {error}")))?
    .map_err(netease_error)
}

#[tauri::command]
pub async fn login_netease_with_sms(
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Arc<NeteaseQrController>>,
    phone: String,
    country_code: String,
    captcha: String,
) -> CommandResult<netease::NeteaseSmsActionResult> {
    require_main_window(&window)?;
    let controller = controller.inner().clone();
    let (store, evidence_root) = netease_roots(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || {
        netease::login_with_sms(
            &controller,
            store,
            evidence_root,
            &phone,
            &country_code,
            &captcha,
        )
    })
    .await
    .map_err(|error| AppError::internal(format!("Netease SMS login task failed: {error}")))?
    .map_err(netease_error)
}

#[tauri::command]
pub fn netease_account_status(window: tauri::WebviewWindow) -> CommandResult<LocalSessionStatus> {
    require_main_window(&window)?;
    let (store, _) = netease_roots(window.app_handle())?;
    netease::account_status(&store).map_err(storage_error)
}

#[tauri::command]
pub fn logout_netease_account(
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Arc<NeteaseQrController>>,
) -> CommandResult<LocalSessionStatus> {
    require_main_window(&window)?;
    let (store, _) = netease_roots(window.app_handle())?;
    netease::logout(controller.inner(), &store).map_err(storage_error)
}

fn netease_roots(app: &tauri::AppHandle) -> CommandResult<(AccountSessionStore, PathBuf)> {
    let development_root = project_root().join(".agent");
    let app_data = app.path().app_data_dir().map_err(|error| {
        AppError::internal(format!("cannot resolve app data directory: {error}"))
    })?;
    let (session_root, evidence_root) = if cfg!(debug_assertions) {
        (
            development_root.join("session-vault"),
            development_root.join("evidence/api"),
        )
    } else {
        (
            app_data.join("session-vault"),
            app_data.join("evidence/api"),
        )
    };
    let store =
        AccountSessionStore::new(session_root).map_err(|error| storage_error(error.to_string()))?;
    Ok((store, evidence_root))
}

fn netease_error(message: String) -> AppError {
    let (kind, code) = match message.as_str() {
        "Netease phone number or country code is invalid" | "Netease SMS captcha is invalid" => {
            (AppErrorKind::InvalidInput, "invalid_input")
        }
        "Netease QR login was cancelled" => (AppErrorKind::Cancelled, "login_cancelled"),
        _ => (AppErrorKind::Unavailable, "netease_operation_failed"),
    };
    AppError::new(kind, code, message).with_provider(MusicSource::Netease)
}

fn storage_error(message: String) -> AppError {
    AppError::new(AppErrorKind::Storage, "session_storage_failed", message)
        .with_provider(MusicSource::Netease)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_errors_have_stable_provider_metadata() {
        let error = netease_error("Netease SMS captcha is invalid".to_string());
        assert_eq!(error.kind, AppErrorKind::InvalidInput);
        assert_eq!(error.code, "invalid_input");
        assert_eq!(error.provider, Some(MusicSource::Netease));
        assert!(!error.retryable);
    }
}
