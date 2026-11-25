use std::{
    collections::BTreeMap,
    fmt, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    domain::{model::QualityLevel, AppError, SourceTrackId},
    providers::media_fetch::FetchedMedia,
    storage::{files::write_atomically, CacheStats},
};

const INDEX_VERSION: u32 = 1;
const INDEX_FILE: &str = "media-index.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredAudioEntry {
    key: String,
    track_id: SourceTrackId,
    quality: QualityLevel,
    size: u64,
    checksum: String,
    accessed_ms: u64,
    #[serde(skip)]
    verified: bool,
    #[serde(skip)]
    leases: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredAudioIndex {
    version: u32,
    entries: Vec<StoredAudioEntry>,
}

#[derive(Debug)]
struct AudioCacheState {
    capacity: u64,
    used: u64,
    entries: BTreeMap<String, StoredAudioEntry>,
}

#[derive(Debug)]
pub struct AudioCache {
    root: PathBuf,
    state: Mutex<AudioCacheState>,
}

pub struct CachedAudio {
    path: PathBuf,
    track_id: SourceTrackId,
    size_bytes: u64,
    key: String,
    cache: Arc<AudioCache>,
}

pub struct CacheWriteError {
    pub error: AppError,
    pub media: FetchedMedia,
}

impl fmt::Debug for CacheWriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CacheWriteError")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for CachedAudio {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CachedAudio")
            .field("track_id", &self.track_id)
            .field("size_bytes", &self.size_bytes)
            .finish_non_exhaustive()
    }
}

impl CachedAudio {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn track_id(&self) -> &SourceTrackId {
        &self.track_id
    }

    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }
}

impl Drop for CachedAudio {
    fn drop(&mut self) {
        let mut state = self
            .cache
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = state.entries.get_mut(&self.key) {
            entry.leases = entry.leases.saturating_sub(1);
        }
        enforce_capacity(&self.cache.root, &mut state);
        let _ = persist_index(&self.cache.root, &state);
    }
}

impl AudioCache {
    pub fn open(root: impl Into<PathBuf>, capacity: u64) -> Result<Self, AppError> {
        if capacity == 0 {
            return Err(AppError::invalid_input(
                "audio cache capacity must be greater than zero",
            ));
        }
        let root = root.into();
        fs::create_dir_all(root.join("media"))?;
        fs::create_dir_all(root.join("tmp"))?;
        let stored = fs::read(root.join(INDEX_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<StoredAudioIndex>(&bytes).ok())
            .filter(|index| index.version == INDEX_VERSION)
            .unwrap_or(StoredAudioIndex {
                version: INDEX_VERSION,
                entries: Vec::new(),
            });
        let entries = reconcile_entries(&root, stored.entries)?;
        let used = entries.values().map(|entry| entry.size).sum();
        let cache = Self {
            root,
            state: Mutex::new(AudioCacheState {
                capacity,
                used,
                entries,
            }),
        };
        {
            let mut state = cache
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            enforce_capacity(&cache.root, &mut state);
            let _ = persist_index(&cache.root, &state);
        }
        Ok(cache)
    }

    pub fn get(
        self: &Arc<Self>,
        track_id: &SourceTrackId,
        quality: QualityLevel,
    ) -> Result<Option<CachedAudio>, AppError> {
        let key = cache_key(track_id, quality);
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = state.entries.get(&key).cloned() else {
            return Ok(None);
        };
        let path = media_path(&self.root, &key);
        let validation = if entry.verified {
            fs::metadata(&path).map(|metadata| metadata.len() == entry.size)
        } else {
            file_checksum(&path)
                .map(|(size, checksum)| size == entry.size && checksum == entry.checksum)
        };
        match validation {
            Ok(true) => {}
            Ok(false) => {
                remove_indexed_entry(&mut state, &key);
                let _ = fs::remove_file(path);
                let _ = persist_index(&self.root, &state);
                return Ok(None);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                remove_indexed_entry(&mut state, &key);
                let _ = persist_index(&self.root, &state);
                return Ok(None);
            }
            Err(error) => return Err(AppError::from(error)),
        }
        if let Some(entry) = state.entries.get_mut(&key) {
            entry.verified = true;
        }
        let cached = lease(self, &mut state, &key).expect("validated entry must exist");
        enforce_capacity(&self.root, &mut state);
        let _ = persist_index(&self.root, &state);
        Ok(Some(cached))
    }

    pub fn put(
        self: &Arc<Self>,
        media: FetchedMedia,
        quality: QualityLevel,
    ) -> Result<CachedAudio, Box<CacheWriteError>> {
        let track_id = media.track_id().clone();
        let key = cache_key(&track_id, quality);
        let (size, checksum) = match file_checksum(media.path()) {
            Ok(checksum) => checksum,
            Err(error) => {
                return Err(Box::new(CacheWriteError {
                    error: AppError::from(error),
                    media,
                }));
            }
        };
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.entries.contains_key(&key) {
            let cached = lease(self, &mut state, &key).expect("existing entry must exist");
            let _ = persist_index(&self.root, &state);
            drop(state);
            drop(media);
            return Ok(cached);
        }
        if media.range().is_some() {
            return Err(Box::new(CacheWriteError {
                error: AppError::invalid_input("partial media cannot enter the audio cache"),
                media,
            }));
        }
        if let Err(failure) = media.persist_into(&media_path(&self.root, &key)) {
            let (error, media) = *failure;
            return Err(Box::new(CacheWriteError { error, media }));
        }
        state.used = state.used.saturating_add(size);
        state.entries.insert(
            key.clone(),
            StoredAudioEntry {
                key: key.clone(),
                track_id,
                quality,
                size,
                checksum,
                accessed_ms: crate::providers::media::now_ms(),
                verified: false,
                leases: 0,
            },
        );
        let cached = lease(self, &mut state, &key).expect("inserted entry must exist");
        enforce_capacity(&self.root, &mut state);
        let _ = persist_index(&self.root, &state);
        Ok(cached)
    }

    pub fn set_capacity(&self, capacity: u64) -> Result<CacheStats, AppError> {
        if capacity == 0 {
            return Err(AppError::invalid_input(
                "audio cache capacity must be greater than zero",
            ));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.capacity = capacity;
        enforce_capacity(&self.root, &mut state);
        let _ = persist_index(&self.root, &state);
        Ok(stats(&state))
    }

    pub fn stats(&self) -> CacheStats {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        stats(&state)
    }

    pub fn clear_unused(&self) -> Result<CacheStats, AppError> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let keys = state
            .entries
            .values()
            .filter(|entry| entry.leases == 0)
            .map(|entry| entry.key.clone())
            .collect::<Vec<_>>();
        for key in keys {
            match fs::remove_file(media_path(&self.root, &key)) {
                Ok(()) => remove_indexed_entry(&mut state, &key),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    remove_indexed_entry(&mut state, &key);
                }
                Err(error) => return Err(error.into()),
            }
        }
        persist_index(&self.root, &state)?;
        Ok(stats(&state))
    }
}

impl Drop for AudioCache {
    fn drop(&mut self) {
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        let _ = persist_index(&self.root, state);
    }
}

fn lease(cache: &Arc<AudioCache>, state: &mut AudioCacheState, key: &str) -> Option<CachedAudio> {
    let entry = state.entries.get_mut(key)?;
    entry.leases = entry.leases.saturating_add(1);
    entry.accessed_ms = crate::providers::media::now_ms();
    Some(CachedAudio {
        path: media_path(&cache.root, key),
        track_id: entry.track_id.clone(),
        size_bytes: entry.size,
        key: key.to_string(),
        cache: Arc::clone(cache),
    })
}

fn reconcile_entries(
    root: &Path,
    stored: Vec<StoredAudioEntry>,
) -> io::Result<BTreeMap<String, StoredAudioEntry>> {
    let mut entries = BTreeMap::new();
    for mut entry in stored {
        if !valid_key(&entry.key) {
            continue;
        }
        let path = media_path(root, &entry.key);
        if fs::metadata(&path)
            .map(|metadata| metadata.len() == entry.size)
            .unwrap_or(false)
        {
            entry.leases = 0;
            entries.insert(entry.key.clone(), entry);
        } else {
            let _ = fs::remove_file(path);
        }
    }
    for file in fs::read_dir(root.join("media"))? {
        let file = file?;
        if !file.file_type()?.is_file() {
            continue;
        }
        let name = file.file_name().to_string_lossy().into_owned();
        let key = name.strip_suffix(".bin").unwrap_or_default();
        if !valid_key(key) || !entries.contains_key(key) {
            let _ = fs::remove_file(file.path());
        }
    }
    Ok(entries)
}

fn enforce_capacity(root: &Path, state: &mut AudioCacheState) {
    let mut candidates = state
        .entries
        .values()
        .filter(|entry| entry.leases == 0)
        .map(|entry| (entry.accessed_ms, entry.key.clone()))
        .collect::<Vec<_>>();
    candidates.sort();
    for (_, key) in candidates {
        if state.used <= state.capacity {
            break;
        }
        match fs::remove_file(media_path(root, &key)) {
            Ok(()) => remove_indexed_entry(state, &key),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                remove_indexed_entry(state, &key);
            }
            Err(_) => {}
        }
    }
}

fn remove_indexed_entry(state: &mut AudioCacheState, key: &str) {
    if let Some(entry) = state.entries.remove(key) {
        state.used = state.used.saturating_sub(entry.size);
    }
}

fn persist_index(root: &Path, state: &AudioCacheState) -> io::Result<()> {
    let bytes = serde_json::to_vec(&StoredAudioIndex {
        version: INDEX_VERSION,
        entries: state.entries.values().cloned().collect(),
    })
    .map_err(io::Error::other)?;
    write_atomically(root, &root.join(INDEX_FILE), &bytes)
}

fn file_checksum(path: &Path) -> io::Result<(u64, String)> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut size = 0_u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size = size.saturating_add(read as u64);
    }
    Ok((size, format!("{:x}", hasher.finalize())))
}

fn cache_key(track_id: &SourceTrackId, quality: QualityLevel) -> String {
    let identity = serde_json::to_vec(&(track_id, quality)).expect("cache identity serializes");
    format!("{:x}", Sha256::digest(identity))
}

fn media_path(root: &Path, key: &str) -> PathBuf {
    root.join("media").join(format!("{key}.bin"))
}

fn valid_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn stats(state: &AudioCacheState) -> CacheStats {
    CacheStats {
        capacity_bytes: state.capacity,
        used_bytes: state.used,
        entries: state.entries.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::MusicSource;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("project root")
                .join(".agent/tmp/audio-cache-tests")
                .join(format!("{name}-{}", std::process::id()));
            if root.exists() {
                fs::remove_dir_all(&root).expect("remove prior audio cache tests");
            }
            fs::create_dir_all(root.join("tmp")).expect("create temporary directory");
            Self(root)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn track(id: &str) -> SourceTrackId {
        SourceTrackId::new(MusicSource::Netease, id).expect("track ID")
    }

    fn fetched(directory: &TestDirectory, name: &str, bytes: &[u8], id: &str) -> FetchedMedia {
        let path = directory.0.join("tmp").join(name);
        fs::write(&path, bytes).expect("write synthetic media");
        FetchedMedia::from_path_for_test(track(id), path)
    }

    #[test]
    fn stores_and_restores_media_by_track_and_requested_quality() {
        let directory = TestDirectory::new("roundtrip");
        {
            let cache = Arc::new(AudioCache::open(&directory.0, 1024).expect("open cache"));
            let cached = cache
                .put(
                    fetched(&directory, "first.tmp", b"audio", "1"),
                    QualityLevel::High,
                )
                .expect("store media");
            assert_eq!(
                fs::read(cached.path()).expect("read cached media"),
                b"audio"
            );
            assert_eq!(cached.size_bytes(), 5);
            drop(cached);
        }
        let cache = Arc::new(AudioCache::open(&directory.0, 1024).expect("restore cache"));
        assert!(cache
            .get(&track("1"), QualityLevel::Lossless)
            .expect("different quality")
            .is_none());
        let cached = cache
            .get(&track("1"), QualityLevel::High)
            .expect("read cache")
            .expect("cached media");
        assert_eq!(cached.track_id(), &track("1"));
        assert_eq!(
            fs::read(cached.path()).expect("read restored media"),
            b"audio"
        );
    }

    #[test]
    fn lru_eviction_skips_leased_entries() {
        let directory = TestDirectory::new("leases");
        let cache = Arc::new(AudioCache::open(&directory.0, 6).expect("open cache"));
        drop(
            cache
                .put(
                    fetched(&directory, "a.tmp", b"aaa", "a"),
                    QualityLevel::High,
                )
                .expect("store a"),
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
        drop(
            cache
                .put(
                    fetched(&directory, "b.tmp", b"bbb", "b"),
                    QualityLevel::High,
                )
                .expect("store b"),
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
        let current = cache
            .get(&track("a"), QualityLevel::High)
            .expect("get current")
            .expect("current media");
        let next = cache
            .put(
                fetched(&directory, "c.tmp", b"ccc", "c"),
                QualityLevel::High,
            )
            .expect("store next");
        assert!(cache
            .get(&track("b"), QualityLevel::High)
            .expect("get evicted")
            .is_none());
        assert_eq!(cache.stats().used_bytes, 6);
        drop((current, next));
        assert_eq!(cache.stats().used_bytes, 6);
    }

    #[test]
    fn same_size_corruption_is_a_cache_miss() {
        let directory = TestDirectory::new("corruption");
        let cache = Arc::new(AudioCache::open(&directory.0, 1024).expect("open cache"));
        let cached = cache
            .put(
                fetched(&directory, "track.tmp", b"audio", "1"),
                QualityLevel::High,
            )
            .expect("store media");
        let path = cached.path().to_path_buf();
        drop(cached);
        fs::write(path, b"video").expect("corrupt cached media");
        assert!(cache
            .get(&track("1"), QualityLevel::High)
            .expect("read corrupt cache")
            .is_none());
        assert_eq!(cache.stats().used_bytes, 0);
    }

    #[test]
    fn protected_overflow_is_evicted_when_a_lease_releases() {
        let directory = TestDirectory::new("deferred-eviction");
        let cache = Arc::new(AudioCache::open(&directory.0, 3).expect("open cache"));
        let current = cache
            .put(
                fetched(&directory, "current.tmp", b"aaa", "current"),
                QualityLevel::High,
            )
            .expect("store current");
        let next = cache
            .put(
                fetched(&directory, "next.tmp", b"bbb", "next"),
                QualityLevel::High,
            )
            .expect("store next");
        assert_eq!(cache.stats().used_bytes, 6);
        assert_eq!(cache.stats().entries, 2);
        drop(current);
        assert_eq!(cache.stats().used_bytes, 3);
        assert!(cache
            .get(&track("current"), QualityLevel::High)
            .expect("get evicted current")
            .is_none());
        assert!(cache
            .get(&track("next"), QualityLevel::High)
            .expect("get protected next")
            .is_some());
        drop(next);
    }

    #[test]
    fn clearing_unused_media_preserves_leases_and_persists_the_index() {
        let directory = TestDirectory::new("clear-unused");
        let cache = Arc::new(AudioCache::open(&directory.0, 1024).expect("open cache"));
        let leased = cache
            .put(
                fetched(&directory, "leased.tmp", b"current", "current"),
                QualityLevel::High,
            )
            .expect("store leased media");
        let leased_path = leased.path().to_path_buf();
        let unused = cache
            .put(
                fetched(&directory, "unused.tmp", b"next", "unused"),
                QualityLevel::High,
            )
            .expect("store unused media");
        let unused_path = unused.path().to_path_buf();
        drop(unused);

        let remaining = cache.clear_unused().expect("clear unused media");
        assert_eq!(remaining.entries, 1);
        assert_eq!(remaining.used_bytes, 7);
        assert!(leased_path.exists());
        assert!(!unused_path.exists());

        drop(leased);
        assert_eq!(
            cache.clear_unused().expect("clear released media").entries,
            0
        );
        assert!(!leased_path.exists());
        drop(cache);
        let restored = AudioCache::open(&directory.0, 1024).expect("restore cache");
        assert_eq!(restored.stats().entries, 0);
        assert_eq!(restored.stats().used_bytes, 0);
    }
}
