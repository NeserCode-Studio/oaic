use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct PortablePaths {
    root: PathBuf,
}

impl PortablePaths {
    pub fn resolve() -> io::Result<Self> {
        let root = portable_root(&env::current_exe()?)?;
        fs::create_dir_all(&root).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "cannot create the portable data directory {}: {error}",
                    root.display()
                ),
            )
        })?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn log_directory(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn cache_directory(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn session_directory(&self) -> PathBuf {
        self.root.join("session-vault")
    }

    pub fn evidence_directory(&self) -> PathBuf {
        self.root.join("evidence").join("api")
    }

    pub fn database_file(&self) -> PathBuf {
        self.root.join("oaic.db")
    }

    pub fn download_directory(&self) -> PathBuf {
        self.root.join("downloads")
    }

    pub fn webview_directory(&self, window_label: &str) -> PathBuf {
        self.root.join("webview").join(window_label)
    }

    #[cfg(test)]
    fn from_root(root: PathBuf) -> Self {
        Self { root }
    }
}

fn portable_root(executable: &Path) -> io::Result<PathBuf> {
    let parent = executable.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the executable path has no parent directory",
        )
    })?;
    Ok(parent.join("app-data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_data_root_is_next_to_the_executable() {
        let executable = PathBuf::from(r"C:\apps\oaic\oaic.exe");
        assert_eq!(
            portable_root(&executable).expect("portable root"),
            PathBuf::from(r"C:\apps\oaic\app-data")
        );
    }

    #[test]
    fn all_application_data_stays_under_the_portable_root() {
        let root = PathBuf::from(r"C:\apps\oaic\app-data");
        let paths = PortablePaths::from_root(root.clone());

        assert_eq!(paths.root(), root);
        assert_eq!(paths.log_directory(), root.join("logs"));
        assert_eq!(paths.cache_directory(), root.join("cache"));
        assert_eq!(paths.session_directory(), root.join("session-vault"));
        assert_eq!(paths.evidence_directory(), root.join("evidence/api"));
        assert_eq!(paths.database_file(), root.join("oaic.db"));
        assert_eq!(paths.download_directory(), root.join("downloads"));
        assert_eq!(paths.webview_directory("main"), root.join("webview/main"));
    }
}
