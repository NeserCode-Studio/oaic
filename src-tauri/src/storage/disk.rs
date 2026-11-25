use std::path::Path;

use crate::domain::{AppError, AppErrorKind};

#[cfg(windows)]
pub fn available_space(directory: &Path) -> Result<u64, AppError> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let path = directory
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let mut available = 0_u64;
    let mut total = 0_u64;
    let mut free = 0_u64;
    let succeeded =
        unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, &mut total, &mut free) };
    if succeeded == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(available)
}

#[cfg(not(windows))]
pub fn available_space(_directory: &Path) -> Result<u64, AppError> {
    Err(AppError::storage(
        "disk free space is only available on Windows",
    ))
}

pub fn ensure_space(
    directory: &Path,
    offset: u64,
    total_bytes: Option<u64>,
) -> Result<(), AppError> {
    let available = available_space(directory)?;
    validate_space(available, offset, total_bytes)
}

fn validate_space(
    available_bytes: u64,
    offset: u64,
    total_bytes: Option<u64>,
) -> Result<(), AppError> {
    let Some(total) = total_bytes else {
        return Ok(());
    };
    let remaining = total
        .checked_sub(offset)
        .ok_or_else(|| AppError::invalid_input("download offset exceeds the total size"))?;
    if available_bytes < remaining {
        return Err(AppError::new(
            AppErrorKind::Storage,
            "download_insufficient_space",
            format!(
                "download needs {remaining} bytes but only {available_bytes} bytes are available"
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_checks_account_for_the_remaining_bytes() {
        validate_space(4, 4, Some(8)).expect("exact space");
        validate_space(0, 4, None).expect("unknown size");
        let error = validate_space(3, 4, Some(8)).expect_err("insufficient space");
        assert_eq!(error.code, "download_insufficient_space");
        assert!(!error.retryable);
    }
}
