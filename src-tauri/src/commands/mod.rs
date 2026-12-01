use crate::domain::AppError;

pub mod access;
pub mod auth;
pub mod cache;
pub mod catalog;
pub mod diagnostics;
pub mod download;
pub mod library;
pub mod matching;
pub mod playback;
pub mod settings;
pub mod system;

pub type CommandResult<T> = Result<T, AppError>;

pub(crate) fn require_main_window(window: &tauri::WebviewWindow) -> CommandResult<()> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "this command is restricted to the main window",
        ))
    }
}

pub(crate) fn require_app_window(window: &tauri::WebviewWindow) -> CommandResult<()> {
    if matches!(window.label(), "main" | "tray") {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "this command is restricted to application windows",
        ))
    }
}

pub(crate) fn project_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .to_path_buf()
}

#[cfg(test)]
mod tests {
    #[test]
    fn project_root_stays_inside_the_workspace() {
        assert!(super::project_root().ends_with("oaic"));
    }
}
