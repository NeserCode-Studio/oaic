use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

use crate::domain::AppError;

#[cfg(windows)]
pub fn pick_directory() -> Result<Option<PathBuf>, AppError> {
    use std::{ffi::c_void, ptr};

    use windows_sys::Win32::{
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{
            SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
            BROWSEINFOW,
        },
    };

    struct ComApartment;

    impl Drop for ComApartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }

    let initialized = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    if initialized < 0 {
        return Err(AppError::storage(
            "Windows folder picker could not initialize COM",
        ));
    }
    let _apartment = ComApartment;
    let mut display_name = [0_u16; 260];
    let browse = BROWSEINFOW {
        hwndOwner: ptr::null_mut(),
        pidlRoot: ptr::null_mut(),
        pszDisplayName: display_name.as_mut_ptr(),
        lpszTitle: ptr::null(),
        ulFlags: BIF_NEWDIALOGSTYLE | BIF_RETURNONLYFSDIRS,
        ..unsafe { std::mem::zeroed() }
    };
    let id_list = unsafe { SHBrowseForFolderW(&browse) };
    if id_list.is_null() {
        return Ok(None);
    }
    let mut path = [0_u16; 260];
    let succeeded = unsafe { SHGetPathFromIDListW(id_list, path.as_mut_ptr()) };
    unsafe { CoTaskMemFree(id_list.cast::<c_void>()) };
    if succeeded == 0 {
        return Err(AppError::storage(
            "the selected folder path could not be read",
        ));
    }
    let length = path
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(path.len());
    Ok(Some(PathBuf::from(String::from_utf16_lossy(
        &path[..length],
    ))))
}

#[cfg(not(windows))]
pub fn pick_directory() -> Result<Option<PathBuf>, AppError> {
    Err(AppError::storage(
        "the native folder picker is only available on Windows",
    ))
}

pub fn open_directory(path: PathBuf) -> Result<(), AppError> {
    Command::new("explorer.exe").arg(path).spawn()?;
    Ok(())
}

pub fn select_file(path: PathBuf) -> Result<(), AppError> {
    Command::new("explorer.exe")
        .args(select_file_arguments(&path))
        .spawn()?;
    Ok(())
}

fn select_file_arguments(path: &Path) -> Vec<OsString> {
    vec![OsString::from("/select,"), path.as_os_str().to_os_string()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_selection_passes_the_selector_and_path_separately() {
        let path = Path::new("D:/su/Music/artist - track.mp3");
        assert_eq!(
            select_file_arguments(path),
            vec![
                OsString::from("/select,"),
                OsString::from("D:/su/Music/artist - track.mp3")
            ]
        );
    }
}
