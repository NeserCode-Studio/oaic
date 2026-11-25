use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, MutexGuard,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub const DEFAULT_CACHE_CAPACITY_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;
const MAX_LYRICS_BYTES: usize = 4 * 1024 * 1024;
const INDEX_VERSION: u32 = 1;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheNamespace {
    Cover,
    Lyrics,
}

impl CacheNamespace {
    fn directory(self) -> &'static str {
        match self {
            Self::Cover => "covers",
            Self::Lyrics => "lyrics",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Cover => "bin",
            Self::Lyrics => "json",
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::Cover => MAX_COVER_BYTES,
            Self::Lyrics => MAX_LYRICS_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub capacity_bytes: u64,
    pub used_bytes: u64,
    pub entries: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredEntry {
    namespace: CacheNamespace,
    key: String,
    size: u64,
    checksum: String,
    accessed_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredIndex {
    version: u32,
    entries: Vec<StoredEntry>,
}

#[derive(Debug)]
struct CacheState {
    capacity: u64,
    used: u64,
    entries: BTreeMap<(CacheNamespace, String), StoredEntry>,
}

#[derive(Debug)]
pub struct FileCache {
    root: PathBuf,
    state: Mutex<CacheState>,
}

impl FileCache {
    pub fn open(root: impl Into<PathBuf>, capacity: u64) -> io::Result<Self> {
        if capacity == 0 {
            return Err(invalid_input("cache capacity must be greater than zero"));
        }
        let root = root.into();
        for directory in ["covers", "lyrics", "tmp"] {
            fs::create_dir_all(root.join(directory))?;
        }
        remove_stale_temporary_files(&root)?;
        let stored = fs::read(root.join("index.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<StoredIndex>(&bytes).ok())
            .filter(|index| index.version == INDEX_VERSION)
            .unwrap_or(StoredIndex {
                version: INDEX_VERSION,
                entries: Vec::new(),
            });
        let entries = reconcile_entries(&root, stored.entries)?;
        let used = entries.values().map(|entry| entry.size).sum();
        let cache = Self {
            root,
            state: Mutex::new(CacheState {
                capacity,
                used,
                entries,
            }),
        };
        {
            let mut state = cache.lock()?;
            enforce_capacity(&cache.root, &mut state)?;
            persist_index(&cache.root, &state)?;
        }
        Ok(cache)
    }

    pub fn get(&self, namespace: CacheNamespace, key: &str) -> io::Result<Option<Vec<u8>>> {
        validate_key(key)?;
        let mut state = self.lock()?;
        let entry_key = (namespace, key.to_string());
        let Some(entry) = state.entries.get(&entry_key).cloned() else {
            return Ok(None);
        };
        let path = entry_path(&self.root, namespace, key);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                remove_indexed_entry(&mut state, &entry_key);
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if bytes.len() as u64 != entry.size || checksum(&bytes) != entry.checksum {
            remove_indexed_entry(&mut state, &entry_key);
            let _ = fs::remove_file(path);
            return Ok(None);
        }
        if let Some(entry) = state.entries.get_mut(&entry_key) {
            entry.accessed_ms = now_ms();
        }
        Ok(Some(bytes))
    }

    pub fn put(&self, namespace: CacheNamespace, key: &str, bytes: &[u8]) -> io::Result<()> {
        validate_key(key)?;
        if bytes.len() > namespace.max_bytes() {
            return Err(invalid_input("cache entry exceeds its per-file size limit"));
        }
        let mut state = self.lock()?;
        if bytes.len() as u64 > state.capacity {
            return Err(invalid_input("cache entry exceeds the configured capacity"));
        }
        let path = entry_path(&self.root, namespace, key);
        write_atomically(&self.root, &path, bytes)?;
        let entry_key = (namespace, key.to_string());
        remove_indexed_entry(&mut state, &entry_key);
        let entry = StoredEntry {
            namespace,
            key: key.to_string(),
            size: bytes.len() as u64,
            checksum: checksum(bytes),
            accessed_ms: now_ms(),
        };
        state.used += entry.size;
        state.entries.insert(entry_key, entry);
        enforce_capacity(&self.root, &mut state)?;
        persist_index(&self.root, &state)
    }

    pub fn remove(&self, namespace: CacheNamespace, key: &str) -> io::Result<bool> {
        validate_key(key)?;
        let mut state = self.lock()?;
        let entry_key = (namespace, key.to_string());
        let existed = state.entries.contains_key(&entry_key);
        remove_indexed_entry(&mut state, &entry_key);
        match fs::remove_file(entry_path(&self.root, namespace, key)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        persist_index(&self.root, &state)?;
        Ok(existed)
    }

    pub fn clear(&self) -> io::Result<()> {
        let mut state = self.lock()?;
        for namespace in [CacheNamespace::Cover, CacheNamespace::Lyrics] {
            for entry in fs::read_dir(self.root.join(namespace.directory()))? {
                let entry = entry?;
                if entry.file_type()?.is_file() {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        state.entries.clear();
        state.used = 0;
        persist_index(&self.root, &state)
    }

    pub fn set_capacity(&self, capacity: u64) -> io::Result<CacheStats> {
        if capacity == 0 {
            return Err(invalid_input("cache capacity must be greater than zero"));
        }
        let mut state = self.lock()?;
        state.capacity = capacity;
        enforce_capacity(&self.root, &mut state)?;
        persist_index(&self.root, &state)?;
        Ok(stats(&state))
    }

    pub fn stats(&self) -> io::Result<CacheStats> {
        let state = self.lock()?;
        Ok(stats(&state))
    }

    fn lock(&self) -> io::Result<MutexGuard<'_, CacheState>> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("cache lock is unavailable"))
    }
}

impl Drop for FileCache {
    fn drop(&mut self) {
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        let _ = persist_index(&self.root, state);
    }
}

fn reconcile_entries(
    root: &Path,
    stored: Vec<StoredEntry>,
) -> io::Result<BTreeMap<(CacheNamespace, String), StoredEntry>> {
    let stored = stored
        .into_iter()
        .filter(|entry| validate_key(&entry.key).is_ok())
        .map(|entry| ((entry.namespace, entry.key.clone()), entry))
        .collect::<BTreeMap<_, _>>();
    let mut entries = BTreeMap::new();
    for namespace in [CacheNamespace::Cover, CacheNamespace::Lyrics] {
        for file in fs::read_dir(root.join(namespace.directory()))? {
            let file = file?;
            if !file.file_type()?.is_file() {
                continue;
            }
            let name = file.file_name();
            let name = name.to_string_lossy();
            let Some(key) = name.strip_suffix(&format!(".{}", namespace.extension())) else {
                continue;
            };
            if validate_key(key).is_err() {
                continue;
            }
            let metadata = file.metadata()?;
            if metadata.len() > namespace.max_bytes() as u64 {
                continue;
            }
            let entry_key = (namespace, key.to_string());
            if let Some(entry) = stored.get(&entry_key) {
                if entry.size == metadata.len() {
                    entries.insert(entry_key, entry.clone());
                    continue;
                }
            }
            let bytes = fs::read(file.path())?;
            let accessed_ms = metadata
                .modified()
                .ok()
                .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or_else(now_ms);
            entries.insert(
                entry_key,
                StoredEntry {
                    namespace,
                    key: key.to_string(),
                    size: bytes.len() as u64,
                    checksum: checksum(&bytes),
                    accessed_ms,
                },
            );
        }
    }
    Ok(entries)
}

fn enforce_capacity(root: &Path, state: &mut CacheState) -> io::Result<()> {
    while state.used > state.capacity {
        let oldest = state
            .entries
            .iter()
            .min_by_key(|(key, entry)| (entry.accessed_ms, (*key).clone()))
            .map(|(key, _)| key.clone());
        let Some(oldest) = oldest else {
            state.used = 0;
            break;
        };
        fs::remove_file(entry_path(root, oldest.0, &oldest.1))?;
        remove_indexed_entry(state, &oldest);
    }
    Ok(())
}

fn remove_indexed_entry(state: &mut CacheState, entry_key: &(CacheNamespace, String)) {
    if let Some(entry) = state.entries.remove(entry_key) {
        state.used = state.used.saturating_sub(entry.size);
    }
}

fn persist_index(root: &Path, state: &CacheState) -> io::Result<()> {
    let index = StoredIndex {
        version: INDEX_VERSION,
        entries: state.entries.values().cloned().collect(),
    };
    let bytes = serde_json::to_vec(&index).map_err(io::Error::other)?;
    write_atomically(root, &root.join("index.json"), &bytes)
}

pub(crate) fn write_atomically(root: &Path, destination: &Path, bytes: &[u8]) -> io::Result<()> {
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = root
        .join("tmp")
        .join(format!("{}-{sequence}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        replace_file(&temporary, destination)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn remove_stale_temporary_files(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root.join("tmp"))? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn entry_path(root: &Path, namespace: CacheNamespace, key: &str) -> PathBuf {
    root.join(namespace.directory())
        .join(format!("{key}.{}", namespace.extension()))
}

fn validate_key(key: &str) -> io::Result<()> {
    if key.len() != 64
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(invalid_input(
            "cache key must be a lowercase SHA-256 hexadecimal digest",
        ));
    }
    Ok(())
}

fn checksum(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn stats(state: &CacheState) -> CacheStats {
    CacheStats {
        capacity_bytes: state.capacity,
        used_bytes: state.used,
        entries: state.entries.len(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn invalid_input(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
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

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("project root")
                .join(".agent/tmp/cache-tests")
                .join(format!("{name}-{}", std::process::id()));
            if root.exists() {
                fs::remove_dir_all(&root).expect("remove prior synthetic cache");
            }
            Self(root)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn key(value: u8) -> String {
        format!("{value:02x}").repeat(32)
    }

    #[test]
    fn stores_namespaced_entries_and_restores_the_index() {
        let directory = TestDirectory::new("roundtrip");
        {
            let cache = FileCache::open(&directory.0, 1024).expect("open cache");
            cache
                .put(CacheNamespace::Cover, &key(1), b"cover")
                .expect("write cover");
            cache
                .put(CacheNamespace::Lyrics, &key(1), b"lyrics")
                .expect("write lyrics");
            assert_eq!(cache.stats().expect("stats").entries, 2);
        }
        let cache = FileCache::open(&directory.0, 1024).expect("reopen cache");
        assert_eq!(
            cache.get(CacheNamespace::Cover, &key(1)).expect("read"),
            Some(b"cover".to_vec())
        );
        assert_eq!(
            cache.get(CacheNamespace::Lyrics, &key(1)).expect("read"),
            Some(b"lyrics".to_vec())
        );
    }

    #[test]
    fn evicts_the_least_recently_used_entry_at_the_capacity() {
        let directory = TestDirectory::new("lru");
        let cache = FileCache::open(&directory.0, 6).expect("open cache");
        cache
            .put(CacheNamespace::Cover, &key(1), b"aaa")
            .expect("a");
        std::thread::sleep(std::time::Duration::from_millis(2));
        cache
            .put(CacheNamespace::Cover, &key(2), b"bbb")
            .expect("b");
        std::thread::sleep(std::time::Duration::from_millis(2));
        cache.get(CacheNamespace::Cover, &key(1)).expect("touch a");
        std::thread::sleep(std::time::Duration::from_millis(2));
        cache
            .put(CacheNamespace::Cover, &key(3), b"ccc")
            .expect("c");
        assert!(cache
            .get(CacheNamespace::Cover, &key(1))
            .expect("a")
            .is_some());
        assert!(cache
            .get(CacheNamespace::Cover, &key(2))
            .expect("b")
            .is_none());
        assert!(cache
            .get(CacheNamespace::Cover, &key(3))
            .expect("c")
            .is_some());
        assert_eq!(cache.stats().expect("stats").used_bytes, 6);
        assert_eq!(cache.set_capacity(3).expect("shrink").used_bytes, 3);
    }

    #[test]
    fn treats_corrupt_content_as_a_miss_and_recovers_a_corrupt_index() {
        let directory = TestDirectory::new("corruption");
        {
            let cache = FileCache::open(&directory.0, 1024).expect("open cache");
            cache
                .put(CacheNamespace::Lyrics, &key(4), b"lyrics")
                .expect("put");
        }
        fs::write(directory.0.join("index.json"), b"not json").expect("corrupt index");
        let cache = FileCache::open(&directory.0, 1024).expect("recover index");
        assert!(cache
            .get(CacheNamespace::Lyrics, &key(4))
            .expect("read")
            .is_some());
        fs::write(
            entry_path(&directory.0, CacheNamespace::Lyrics, &key(4)),
            b"bad",
        )
        .expect("corrupt content");
        assert_eq!(
            cache.get(CacheNamespace::Lyrics, &key(4)).expect("read"),
            None
        );
        assert_eq!(cache.stats().expect("stats").used_bytes, 0);
    }

    #[test]
    fn rejects_path_traversal_and_oversized_entries() {
        let directory = TestDirectory::new("validation");
        let cache = FileCache::open(&directory.0, 8).expect("open cache");
        assert!(cache
            .put(CacheNamespace::Cover, "../outside", b"bad")
            .is_err());
        assert!(cache
            .put(CacheNamespace::Cover, &key(0xab).to_uppercase(), b"bad")
            .is_err());
        assert!(cache
            .put(CacheNamespace::Cover, &key(1), b"123456789")
            .is_err());
        assert_eq!(cache.stats().expect("stats").entries, 0);
        cache.clear().expect("clear empty cache");
    }
}
