pub mod session;
pub mod vault;

#[cfg(windows)]
mod dpapi;

use std::sync::atomic::{compiler_fence, Ordering};

pub(crate) fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: each byte is a valid, uniquely owned mutable location.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}
