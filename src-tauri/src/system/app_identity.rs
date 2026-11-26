#[cfg(windows)]
pub fn set_process_app_user_model_id(identifier: &str) -> Result<(), i32> {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    let app_id = null_terminated_utf16(identifier);
    let result = unsafe { SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr()) };
    if result == 0 {
        Ok(())
    } else {
        Err(result)
    }
}

#[cfg(windows)]
fn null_terminated_utf16(value: &str) -> Vec<u16> {
    let mut encoded: Vec<u16> = value.encode_utf16().collect();
    encoded.push(0);
    encoded
}

#[cfg(all(windows, test))]
mod tests {
    #[test]
    fn app_id_is_null_terminated_utf16() {
        assert_eq!(
            super::null_terminated_utf16("oaic"),
            vec![0x6f, 0x61, 0x69, 0x63, 0]
        );
    }
}
