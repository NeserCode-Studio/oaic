use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{compiler_fence, Ordering},
};

#[derive(Debug)]
pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: each byte is a valid, uniquely owned mutable location.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

#[derive(Debug, Clone)]
pub struct SessionVault {
    root: PathBuf,
}

impl SessionVault {
    pub fn new(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    #[cfg(windows)]
    pub fn save(&self, provider: &str, session: &[u8]) -> io::Result<()> {
        let path = self.path(provider)?;
        let encrypted = super::dpapi::protect(session, provider.as_bytes())?;
        let temporary = path.with_extension("tmp");
        let mut file = fs::File::create(&temporary)?;
        file.write_all(&encrypted)?;
        file.sync_all()?;
        if let Err(error) = replace_file(&temporary, &path) {
            let _ = fs::remove_file(temporary);
            return Err(error);
        }
        Ok(())
    }

    #[cfg(windows)]
    pub fn load(&self, provider: &str) -> io::Result<Option<SecretBytes>> {
        let path = self.path(provider)?;
        if !path.exists() {
            return Ok(None);
        }
        let encrypted = fs::read(path)?;
        let decrypted = super::dpapi::unprotect(&encrypted, provider.as_bytes())?;
        Ok(Some(SecretBytes(decrypted)))
    }

    pub fn contains(&self, provider: &str) -> io::Result<bool> {
        Ok(self.path(provider)?.exists())
    }

    pub fn remove(&self, provider: &str) -> io::Result<bool> {
        let path = self.path(provider)?;
        if !path.exists() {
            return Ok(false);
        }
        fs::remove_file(path)?;
        Ok(true)
    }

    fn path(&self, provider: &str) -> io::Result<PathBuf> {
        if provider.is_empty()
            || provider.len() > 64
            || !provider
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "provider must be a safe slug",
            ));
        }
        Ok(self.root.join(format!("{provider}.session.dpapi")))
    }
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let source = source
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    // SAFETY: both UTF-16 paths are NUL-terminated and live for the call.
    let succeeded = unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if succeeded == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process;

    use super::*;

    fn test_vault(name: &str) -> SessionVault {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent")
            .join("tmp")
            .join("vault-tests")
            .join(format!("{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        SessionVault::new(root).expect("create vault")
    }

    #[cfg(windows)]
    #[test]
    fn roundtrip_remove_and_reject_wrong_provider() {
        let vault = test_vault("roundtrip");
        vault.save("qq", b"synthetic-session").expect("save");
        assert!(vault.contains("qq").expect("contains"));
        let loaded = vault.load("qq").expect("load").expect("session");
        assert_eq!(loaded.as_slice(), b"synthetic-session");
        fs::copy(
            vault.path("qq").expect("qq path"),
            vault.path("netease").expect("netease path"),
        )
        .expect("copy ciphertext for wrong-provider test");
        assert!(vault.load("netease").is_err());
        assert!(vault.remove("qq").expect("remove"));
        assert!(!vault.contains("qq").expect("contains"));
        let _ = fs::remove_dir_all(&vault.root);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_tampering_and_unsafe_paths() {
        let vault = test_vault("tampering");
        vault.save("netease", b"synthetic-session").expect("save");
        let path = vault.path("netease").expect("path");
        let mut encrypted = fs::read(&path).expect("read encrypted session");
        let last = encrypted.last_mut().expect("non-empty ciphertext");
        *last ^= 1;
        fs::write(path, encrypted).expect("tamper ciphertext");
        assert!(vault.load("netease").is_err());
        assert!(vault.save("../escape", b"invalid").is_err());
        let _ = fs::remove_dir_all(&vault.root);
    }
}
