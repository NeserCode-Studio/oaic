use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::domain::AppError;

use super::{require_main_window, CommandResult};

const MAX_SETTINGS_EXPORT_BYTES: usize = 1024 * 1024;

#[tauri::command]
pub fn export_settings_json(
    window: tauri::WebviewWindow,
    content: String,
) -> CommandResult<Option<String>> {
    require_main_window(&window)?;
    if content.len() > MAX_SETTINGS_EXPORT_BYTES {
        return Err(AppError::invalid_input(
            "settings export is larger than 1 MB",
        ));
    }
    serde_json::from_str::<serde_json::Value>(&content)
        .map_err(|_| AppError::invalid_input("settings export must contain valid JSON"))?;
    let Some(directory) = crate::downloads::platform::pick_directory()? else {
        return Ok(None);
    };
    let destination = write_settings_export(&directory, &content)?;
    Ok(Some(destination.to_string_lossy().into_owned()))
}

fn write_settings_export(directory: &Path, content: &str) -> Result<PathBuf, AppError> {
    if !directory.is_absolute() {
        return Err(AppError::invalid_input(
            "the settings export directory must be absolute",
        ));
    }
    if !directory.is_dir() {
        return Err(AppError::invalid_input(
            "the settings export directory is unavailable",
        ));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| AppError::internal("system time is before the unix epoch"))?
        .as_millis();
    let destination = unique_export_path(directory, now)?;
    let temporary = directory.join(format!(".oaic-settings-{now:020}.tmp"));
    fs::write(&temporary, content)?;
    fs::rename(&temporary, &destination)?;
    Ok(destination)
}

fn unique_export_path(directory: &Path, now: u128) -> Result<PathBuf, AppError> {
    let stem = format!("oaic-settings-{now}");
    for index in 1..=1_000_u32 {
        let file_name = if index == 1 {
            format!("{stem}.json")
        } else {
            format!("{stem}-{index}.json")
        };
        let destination = directory.join(file_name);
        if !destination.exists() {
            return Ok(destination);
        }
    }
    Err(AppError::storage(
        "a unique settings export file name could not be allocated",
    ))
}

#[cfg(test)]
mod tests {
    use std::process;

    use super::*;

    fn test_directory(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join(".agent/tmp/settings-export-tests")
            .join(format!("{name}-{}", process::id()))
    }

    #[test]
    fn settings_export_writes_unique_json_files_inside_selected_directory() {
        let directory = test_directory("write");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("create test directory");

        let first =
            write_settings_export(&directory, "{\"version\":1}").expect("write first export");
        let second =
            write_settings_export(&directory, "{\"version\":1}").expect("write second export");

        assert_eq!(first.parent(), Some(directory.as_path()));
        assert_eq!(second.parent(), Some(directory.as_path()));
        assert_ne!(first, second);
        assert_eq!(
            fs::read_to_string(&first).expect("read export"),
            "{\"version\":1}"
        );
        assert!(fs::read_dir(&directory)
            .expect("read test directory")
            .filter_map(Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp")));

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn settings_export_rejects_unavailable_directories() {
        let directory = test_directory("unavailable");
        let _ = fs::remove_dir_all(&directory);
        let error =
            write_settings_export(&directory, "{}").expect_err("missing directory rejected");
        assert_eq!(error.kind, crate::domain::AppErrorKind::InvalidInput);
    }
}
