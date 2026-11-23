use std::{ffi::c_void, io, ptr};

use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

pub fn protect(data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
    if data.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot protect an empty session",
        ));
    }
    let input = blob(data)?;
    let entropy = blob(entropy)?;
    let mut output = empty_blob();
    let description = wide("oaic session vault");
    // SAFETY: all blobs point to live buffers for the duration of the call;
    // DPAPI allocates the output buffer, which is released by `take_output`.
    let succeeded = unsafe {
        CryptProtectData(
            &input,
            description.as_ptr(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if succeeded == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CryptProtectData returned an owned LocalAlloc buffer.
    unsafe { take_output(output) }
}

pub fn unprotect(data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
    if data.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "encrypted session is empty",
        ));
    }
    let input = blob(data)?;
    let entropy = blob(entropy)?;
    let mut output = empty_blob();
    // SAFETY: all input blobs remain live; no UI or optional prompt is enabled.
    let succeeded = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if succeeded == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CryptUnprotectData returned an owned LocalAlloc buffer.
    unsafe { take_output(output) }
}

fn blob(data: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    let cb_data = u32::try_from(data.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "DPAPI input exceeds the Win32 limit",
        )
    })?;
    Ok(CRYPT_INTEGER_BLOB {
        cbData: cb_data,
        pbData: data.as_ptr().cast_mut(),
    })
}

fn empty_blob() -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

unsafe fn take_output(output: CRYPT_INTEGER_BLOB) -> io::Result<Vec<u8>> {
    let len = output.cbData as usize;
    if output.pbData.is_null() {
        return Err(io::Error::other("DPAPI returned a null output buffer"));
    }
    // SAFETY: DPAPI guarantees `cbData` readable bytes at `pbData`.
    let result = unsafe { std::slice::from_raw_parts(output.pbData, len) }.to_vec();
    // SAFETY: DPAPI output is allocated by LocalAlloc and must be freed once.
    let local = unsafe { LocalFree(output.pbData.cast::<c_void>()) };
    if !local.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}
