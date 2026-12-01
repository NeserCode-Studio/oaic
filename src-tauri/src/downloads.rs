pub(crate) mod platform;

use std::{
    collections::HashMap,
    fs,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, RwLock,
    },
    time::{Duration, Instant},
};

use crate::{
    domain::{
        events::VersionedEvent,
        model::{AudioQuality, DownloadJob, DownloadSettings, DownloadState, QualityLevel, Track},
        AppError, AppErrorKind,
    },
    providers::{
        async_util::{run_cancellable, Race},
        media_fetch::{MediaFetchService, MediaProgressCallback},
        CancellationToken, MediaRateLimiter, MediaResolutionService,
    },
    storage::{available_space, ensure_space, Database, DownloadStore},
};

const DEFAULT_CONCURRENCY: usize = 2;
const MIN_SPEED_LIMIT_BYTES_PER_SECOND: u64 = 1024 * 1024;
const MAX_SPEED_LIMIT_BYTES_PER_SECOND: u64 = 100 * 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const RESOLUTION_TIMEOUT: Duration = Duration::from_secs(120);
const PORTABLE_DOWNLOAD_DIRECTORY: &str = "$OAIC_APP_DATA/downloads";

pub type DownloadEvent = VersionedEvent<DownloadJob>;
type EventSink = Arc<dyn Fn(DownloadEvent) + Send + Sync>;
type ExecutorFuture<'a> =
    Pin<Box<dyn Future<Output = Result<DownloadOutput, AppError>> + Send + 'a>>;

struct DownloadOutput {
    size_bytes: u64,
    quality: AudioQuality,
}

trait DownloadExecutor: Send + Sync {
    fn execute(
        &self,
        job: DownloadJob,
        partial_path: PathBuf,
        offset: u64,
        cancellation: CancellationToken,
        progress: MediaProgressCallback,
        rate_limiter: MediaRateLimiter,
    ) -> ExecutorFuture<'_>;
}

struct MediaDownloadExecutor {
    resolver: Arc<MediaResolutionService>,
    fetcher: Arc<MediaFetchService>,
}

impl DownloadExecutor for MediaDownloadExecutor {
    fn execute(
        &self,
        job: DownloadJob,
        partial_path: PathBuf,
        offset: u64,
        cancellation: CancellationToken,
        progress: MediaProgressCallback,
        rate_limiter: MediaRateLimiter,
    ) -> ExecutorFuture<'_> {
        Box::pin(async move {
            let resolution = run_cancellable(
                self.resolver
                    .resolve(job.track.id.clone(), job.requested_quality),
                Instant::now() + RESOLUTION_TIMEOUT,
                &cancellation,
            )
            .await;
            let media = match resolution {
                Race::Ready(result) => result?,
                Race::TimedOut => return Err(download_timeout()),
                Race::Cancelled => return Err(download_cancelled()),
            };
            let size_bytes = self
                .fetcher
                .fetch_into_with_rate(
                    &media,
                    &partial_path,
                    offset,
                    cancellation,
                    progress,
                    Some(rate_limiter),
                )
                .await?;
            Ok(DownloadOutput {
                size_bytes,
                quality: media.quality,
            })
        })
    }
}

#[derive(Clone)]
struct Attempt {
    generation: u64,
    cancellation: CancellationToken,
}

pub struct DownloadManager {
    store: DownloadStore,
    default_root: PathBuf,
    root: RwLock<PathBuf>,
    executor: Arc<dyn DownloadExecutor>,
    concurrency_limit: usize,
    rate_limiter: MediaRateLimiter,
    attempts: Mutex<HashMap<u64, Attempt>>,
    scheduler: Mutex<()>,
    next_generation: AtomicU64,
    event_version: AtomicU64,
    event_sink: Mutex<Option<EventSink>>,
}

impl DownloadManager {
    pub fn new(
        resolver: Arc<MediaResolutionService>,
        fetcher: Arc<MediaFetchService>,
        database: Arc<Database>,
        root: impl Into<PathBuf>,
    ) -> Result<Arc<Self>, AppError> {
        Self::with_executor(
            database,
            root.into(),
            DEFAULT_CONCURRENCY,
            Arc::new(MediaDownloadExecutor { resolver, fetcher }),
        )
    }

    fn with_executor(
        database: Arc<Database>,
        root: PathBuf,
        concurrency_limit: usize,
        executor: Arc<dyn DownloadExecutor>,
    ) -> Result<Arc<Self>, AppError> {
        let store = DownloadStore::new(database);
        let default_root = root;
        let root = match store.saved_directory()? {
            Some(directory) if directory == Path::new(PORTABLE_DOWNLOAD_DIRECTORY) => {
                default_root.clone()
            }
            Some(directory) => directory,
            None => default_root.clone(),
        };
        let speed_limit = validate_speed_limit(store.saved_speed_limit()?.unwrap_or(0))?;
        if !root.is_absolute() {
            return Err(AppError::invalid_input(
                "the download directory must be an absolute path",
            ));
        }
        fs::create_dir_all(root.join(".part"))?;
        store.backfill_directories(&root)?;
        store.recover_interrupted()?;
        for job in store.list()? {
            let job_root = PathBuf::from(&job.directory);
            match job.state {
                DownloadState::Cancelled => {
                    let _ = fs::remove_file(partial_path(&job_root, job.id));
                }
                DownloadState::Paused | DownloadState::Failed => {
                    sync_partial_progress(&store, &job_root, &job)?;
                }
                _ => {}
            }
        }
        Ok(Arc::new(Self {
            store,
            default_root,
            root: RwLock::new(root),
            executor,
            concurrency_limit: concurrency_limit.max(1),
            rate_limiter: MediaRateLimiter::new(speed_limit),
            attempts: Mutex::new(HashMap::new()),
            scheduler: Mutex::new(()),
            next_generation: AtomicU64::new(1),
            event_version: AtomicU64::new(1),
            event_sink: Mutex::new(None),
        }))
    }

    pub fn set_event_sink(&self, sink: EventSink) {
        *self
            .event_sink
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sink);
    }

    pub fn list(&self) -> Result<Vec<DownloadJob>, AppError> {
        self.store.list()
    }

    pub fn clear_finished(&self) -> Result<usize, AppError> {
        self.store.clear_finished()
    }

    pub fn settings(&self) -> Result<DownloadSettings, AppError> {
        let directory = self.current_root();
        let available_bytes = available_space(&directory)?;
        Ok(DownloadSettings {
            directory: directory.to_string_lossy().into_owned(),
            available_bytes,
            speed_limit_bytes_per_second: self.rate_limiter.bytes_per_second(),
        })
    }

    pub fn choose_directory(&self) -> Result<DownloadSettings, AppError> {
        if let Some(directory) = platform::pick_directory()? {
            self.set_directory(directory)?;
        }
        self.settings()
    }

    pub fn set_directory(&self, directory: PathBuf) -> Result<DownloadSettings, AppError> {
        if !directory.is_absolute() {
            return Err(AppError::invalid_input(
                "the download directory must be an absolute path",
            ));
        }
        fs::create_dir_all(directory.join(".part"))?;
        if !fs::metadata(&directory)?.is_dir() {
            return Err(AppError::invalid_input(
                "the download location must be a directory",
            ));
        }
        let stored_directory = if same_directory(&directory, &self.default_root) {
            Path::new(PORTABLE_DOWNLOAD_DIRECTORY)
        } else {
            directory.as_path()
        };
        self.store.save_directory(stored_directory)?;
        *self.root.write().unwrap_or_else(|error| error.into_inner()) = directory;
        self.settings()
    }

    pub fn set_speed_limit(&self, bytes_per_second: u64) -> Result<DownloadSettings, AppError> {
        let bytes_per_second = validate_speed_limit(bytes_per_second)?;
        self.store.save_speed_limit(bytes_per_second)?;
        self.rate_limiter.set_bytes_per_second(bytes_per_second);
        self.settings()
    }

    pub fn open_default_directory(&self) -> Result<(), AppError> {
        platform::open_directory(self.current_root())
    }

    pub fn open_location(&self, id: u64) -> Result<(), AppError> {
        let job = self.store.get(id)?;
        let (path, select) = location_for_job(&job)?;
        if select {
            if !fs::metadata(&path)?.is_file() {
                return Err(AppError::storage("the completed download is not a file"));
            }
            platform::select_file(path)
        } else {
            if !fs::metadata(&path)?.is_dir() {
                return Err(AppError::storage("the download directory is unavailable"));
            }
            platform::open_directory(path)
        }
    }

    fn current_root(&self) -> PathBuf {
        self.root
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn start(
        self: &Arc<Self>,
        track: Track,
        quality: QualityLevel,
    ) -> Result<DownloadJob, AppError> {
        let root = self.current_root();
        let job = self.store.create(track, quality, &root)?;
        self.emit(&job);
        self.pump();
        Ok(job)
    }

    pub fn pause(&self, id: u64) -> Result<DownloadJob, AppError> {
        let job = self.store.pause(id)?.ok_or_else(invalid_transition)?;
        if let Some(attempt) = self.attempt(id) {
            attempt.cancellation.cancel();
        }
        self.emit(&job);
        Ok(job)
    }

    pub fn resume(self: &Arc<Self>, id: u64) -> Result<DownloadJob, AppError> {
        let job = self.store.resume(id)?.ok_or_else(invalid_transition)?;
        self.emit(&job);
        self.pump();
        Ok(job)
    }

    pub fn retry(self: &Arc<Self>, id: u64) -> Result<DownloadJob, AppError> {
        let job = self.store.retry(id)?.ok_or_else(invalid_transition)?;
        self.emit(&job);
        self.pump();
        Ok(job)
    }

    pub fn cancel(self: &Arc<Self>, id: u64) -> Result<DownloadJob, AppError> {
        let job = self.store.cancel(id)?.ok_or_else(invalid_transition)?;
        if let Some(attempt) = self.attempt(id) {
            attempt.cancellation.cancel();
        } else {
            let _ = fs::remove_file(partial_path(Path::new(&job.directory), id));
        }
        self.emit(&job);
        Ok(job)
    }

    fn attempt(&self, id: u64) -> Option<Attempt> {
        self.attempts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&id)
            .cloned()
    }

    fn is_current_attempt(&self, id: u64, generation: u64) -> bool {
        self.attempt(id)
            .is_some_and(|attempt| attempt.generation == generation)
    }

    fn pump(self: &Arc<Self>) {
        let _scheduler = self
            .scheduler
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        loop {
            if self
                .attempts
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .len()
                >= self.concurrency_limit
            {
                break;
            }
            let Ok(Some(candidate)) = self.store.next_queued() else {
                break;
            };
            if self.attempt(candidate.id).is_some() {
                break;
            }
            let Ok(Some(job)) = self.store.mark_downloading(candidate.id) else {
                continue;
            };
            let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
            let attempt = Attempt {
                generation,
                cancellation: CancellationToken::default(),
            };
            self.attempts
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(job.id, attempt.clone());
            if self
                .store
                .get(job.id)
                .is_ok_and(|current| current.state != DownloadState::Downloading)
            {
                self.attempts
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&job.id);
                continue;
            }
            self.emit(&job);
            let manager = Arc::clone(self);
            tauri::async_runtime::spawn(async move {
                manager.run(job.id, generation, attempt.cancellation).await;
            });
        }
    }

    async fn run(self: Arc<Self>, id: u64, generation: u64, cancellation: CancellationToken) {
        let result = self.execute_attempt(id, generation, cancellation).await;
        match result {
            Ok(output) => self.complete_attempt(id, generation, output),
            Err(error) if error.kind == AppErrorKind::Cancelled => {
                if self
                    .store
                    .get(id)
                    .is_ok_and(|job| job.state == DownloadState::Downloading)
                {
                    let _ = self.store.pause(id);
                }
            }
            Err(error) => {
                if self.is_current_attempt(id, generation) {
                    let _ = self.store.fail(id, &error);
                }
            }
        }
        self.finish_attempt(id, generation);
    }

    async fn execute_attempt(
        self: &Arc<Self>,
        id: u64,
        generation: u64,
        cancellation: CancellationToken,
    ) -> Result<DownloadOutput, AppError> {
        let job = self.store.get(id)?;
        let root = PathBuf::from(&job.directory);
        fs::create_dir_all(root.join(".part"))?;
        ensure_space(&root, job.downloaded_bytes, job.total_bytes)?;
        let partial_path = partial_path(&root, id);
        let offset = prepare_partial(&partial_path, job.downloaded_bytes)?;
        if offset != job.downloaded_bytes {
            self.report_progress(id, generation, offset, job.total_bytes);
        }
        let last_update = Arc::new(Mutex::new(None::<Instant>));
        let callback_manager = Arc::clone(self);
        let progress: MediaProgressCallback = Arc::new(move |written, total| {
            let should_report = total == Some(written) || {
                let mut last = last_update
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if last.is_none_or(|last| last.elapsed() >= PROGRESS_INTERVAL) {
                    *last = Some(Instant::now());
                    true
                } else {
                    false
                }
            };
            if should_report {
                callback_manager.report_progress(id, generation, written, total);
            }
        });
        let rate_limiter = self.rate_limiter.clone();
        self.executor
            .execute(
                job,
                partial_path,
                offset,
                cancellation,
                progress,
                rate_limiter,
            )
            .await
    }

    fn report_progress(&self, id: u64, generation: u64, written: u64, total: Option<u64>) {
        if !self.is_current_attempt(id, generation) {
            return;
        }
        if let Ok(Some(job)) = self.store.progress(id, written, total) {
            self.emit(&job);
        }
    }

    fn complete_attempt(&self, id: u64, generation: u64, output: DownloadOutput) {
        if !self.is_current_attempt(id, generation) {
            return;
        }
        let Ok(job) = self.store.get(id) else {
            return;
        };
        if job.state == DownloadState::Cancelled {
            return;
        }
        let root = PathBuf::from(&job.directory);
        let file_name = download_file_name(&job, &output.quality);
        let source = partial_path(&root, id);
        let file_name = match move_to_unique_destination(&source, &root, &file_name) {
            Ok(file_name) => file_name,
            Err(error) => {
                let _ = self.store.fail(id, &error);
                return;
            }
        };
        let destination = root.join(&file_name);
        match self
            .store
            .complete(id, output.size_bytes, &output.quality, &file_name)
        {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                let _ = fs::remove_file(destination);
            }
        }
    }

    fn finish_attempt(self: &Arc<Self>, id: u64, generation: u64) {
        let mut attempts = self
            .attempts
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let removed = attempts
            .get(&id)
            .is_some_and(|attempt| attempt.generation == generation);
        if removed {
            attempts.remove(&id);
        }
        drop(attempts);
        if !removed {
            return;
        }
        if let Ok(job) = self.store.get(id) {
            let root = PathBuf::from(&job.directory);
            if job.state == DownloadState::Cancelled {
                let _ = fs::remove_file(partial_path(&root, id));
            } else if matches!(
                job.state,
                DownloadState::Paused | DownloadState::Failed | DownloadState::Queued
            ) {
                let _ = sync_partial_progress(&self.store, &root, &job);
            }
            if let Ok(job) = self.store.get(id) {
                self.emit(&job);
            }
        }
        self.pump();
    }

    fn emit(&self, job: &DownloadJob) {
        let sink = self
            .event_sink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let Some(sink) = sink else {
            return;
        };
        sink(VersionedEvent {
            version: self.event_version.fetch_add(1, Ordering::Relaxed),
            payload: job.clone(),
        });
    }
}

fn prepare_partial(path: &Path, expected: u64) -> Result<u64, AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let actual = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    if actual == expected {
        return Ok(actual);
    }
    fs::File::create(path)?.sync_all()?;
    Ok(0)
}

fn partial_path(root: &Path, id: u64) -> PathBuf {
    root.join(".part").join(format!("{id}.part"))
}

fn sync_partial_progress(
    store: &DownloadStore,
    root: &Path,
    job: &DownloadJob,
) -> Result<(), AppError> {
    let actual = match fs::metadata(partial_path(root, job.id)) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    if actual != job.downloaded_bytes {
        store.progress(job.id, actual, job.total_bytes)?;
    }
    Ok(())
}

fn download_file_name(job: &DownloadJob, quality: &AudioQuality) -> String {
    let extension = quality
        .format
        .as_deref()
        .filter(|format| {
            !format.is_empty()
                && format.len() <= 8
                && format.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .unwrap_or("audio")
        .to_ascii_lowercase();
    format!("{}.{}", download_file_stem(job), extension)
}

fn download_file_stem(job: &DownloadJob) -> String {
    let artists = job
        .track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let raw = if artists.is_empty() {
        job.track.title.clone()
    } else {
        format!("{artists} - {}", job.track.title)
    };
    let sanitized = raw
        .chars()
        .map(|character| {
            if character.is_control() || "<>:\"/\\|?*".contains(character) {
                '_'
            } else {
                character
            }
        })
        .take(120)
        .collect::<String>();
    let trimmed = sanitized.trim_matches([' ', '.']);
    let mut stem = if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed.to_string()
    };
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper[3..]
                .chars()
                .all(|character| ('1'..='9').contains(&character)));
    if reserved {
        stem.insert(0, '_');
    }
    stem
}

fn move_to_unique_destination(
    source: &Path,
    root: &Path,
    file_name: &str,
) -> Result<String, AppError> {
    let (stem, extension) = file_name
        .rsplit_once('.')
        .ok_or_else(|| AppError::internal("the download file name has no extension"))?;
    for index in 1..=1_000_u32 {
        let candidate = if index == 1 {
            file_name.to_string()
        } else {
            format!("{stem} ({index}).{extension}")
        };
        let destination = root.join(&candidate);
        if destination.exists() {
            continue;
        }
        match fs::rename(source, &destination) {
            Ok(()) => return Ok(candidate),
            Err(error)
                if error.kind() == std::io::ErrorKind::AlreadyExists
                    || matches!(error.raw_os_error(), Some(17 | 183)) =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(AppError::storage(
        "a unique download file name could not be allocated",
    ))
}

fn location_for_job(job: &DownloadJob) -> Result<(PathBuf, bool), AppError> {
    let root = PathBuf::from(&job.directory);
    if !root.is_absolute() {
        return Err(AppError::storage("the download directory is invalid"));
    }
    if job.state != DownloadState::Completed {
        return Ok((root, false));
    }
    let file_name = job
        .file_name
        .as_deref()
        .ok_or_else(|| AppError::storage("the completed download has no file name"))?;
    let mut components = Path::new(file_name).components();
    if !matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    ) {
        return Err(AppError::storage("the completed download path is invalid"));
    }
    Ok((root.join(file_name), true))
}

fn invalid_transition() -> AppError {
    AppError::invalid_input("the download job does not allow this state transition")
}

fn same_directory(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn validate_speed_limit(bytes_per_second: u64) -> Result<u64, AppError> {
    if bytes_per_second == 0
        || (MIN_SPEED_LIMIT_BYTES_PER_SECOND..=MAX_SPEED_LIMIT_BYTES_PER_SECOND)
            .contains(&bytes_per_second)
    {
        Ok(bytes_per_second)
    } else {
        Err(AppError::invalid_input(
            "download speed limit must be 0 or between 1 MB/s and 100 MB/s",
        ))
    }
}

fn download_timeout() -> AppError {
    AppError::new(
        AppErrorKind::Timeout,
        "download_resolution_timeout",
        "media resolution timed out",
    )
}

fn download_cancelled() -> AppError {
    AppError::new(
        AppErrorKind::Cancelled,
        "download_cancelled",
        "download was cancelled",
    )
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Condvar,
        },
        thread,
    };

    use crate::domain::{
        model::{ArtistSummary, Availability},
        MusicSource, SourceId, SourceTrackId,
    };

    use super::*;

    const DATA: &[u8; 8] = b"abcdefgh";

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(".agent/tmp/download-tests")
                .join(format!("{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct ActiveGuard(Arc<AtomicUsize>);

    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct StubExecutor {
        active: Arc<AtomicUsize>,
        max_active: Arc<AtomicUsize>,
        attempts: Arc<Mutex<Vec<u64>>>,
        offsets: Arc<Mutex<Vec<u64>>>,
        gate: Arc<(Mutex<bool>, Condvar)>,
        failures: Arc<AtomicUsize>,
    }

    impl StubExecutor {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                active: Arc::new(AtomicUsize::new(0)),
                max_active: Arc::new(AtomicUsize::new(0)),
                attempts: Arc::new(Mutex::new(Vec::new())),
                offsets: Arc::new(Mutex::new(Vec::new())),
                gate: Arc::new((Mutex::new(false), Condvar::new())),
                failures: Arc::new(AtomicUsize::new(0)),
            })
        }

        fn open_gate(&self) {
            let (lock, signal) = &*self.gate;
            *lock.lock().expect("gate") = true;
            signal.notify_all();
        }
    }

    impl DownloadExecutor for StubExecutor {
        fn execute(
            &self,
            job: DownloadJob,
            partial_path: PathBuf,
            offset: u64,
            cancellation: CancellationToken,
            progress: MediaProgressCallback,
            _rate_limiter: MediaRateLimiter,
        ) -> ExecutorFuture<'_> {
            let active = Arc::clone(&self.active);
            let max_active = Arc::clone(&self.max_active);
            let attempts = Arc::clone(&self.attempts);
            let offsets = Arc::clone(&self.offsets);
            let gate = Arc::clone(&self.gate);
            let failures = Arc::clone(&self.failures);
            Box::pin(async move {
                tauri::async_runtime::spawn_blocking(move || {
                    let active_now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(active_now, Ordering::SeqCst);
                    let _guard = ActiveGuard(active);
                    attempts.lock().expect("attempts").push(job.id);
                    offsets.lock().expect("offsets").push(offset);
                    if offset == 0 {
                        fs::write(&partial_path, &DATA[..4])?;
                        progress(4, Some(8));
                    }
                    if failures.load(Ordering::SeqCst) > 0 {
                        failures.fetch_sub(1, Ordering::SeqCst);
                        return Err(AppError::new(
                            AppErrorKind::Timeout,
                            "synthetic_download_failure",
                            "synthetic download failure",
                        ));
                    }
                    let (lock, signal) = &*gate;
                    let mut open = lock.lock().expect("gate");
                    while !*open {
                        if cancellation.is_cancelled() {
                            return Err(download_cancelled());
                        }
                        let (next, _) = signal
                            .wait_timeout(open, Duration::from_millis(5))
                            .expect("wait for gate");
                        open = next;
                    }
                    drop(open);
                    if cancellation.is_cancelled() {
                        return Err(download_cancelled());
                    }
                    let mut file = fs::OpenOptions::new().append(true).open(&partial_path)?;
                    file.write_all(&DATA[4..])?;
                    progress(8, Some(8));
                    Ok(DownloadOutput {
                        size_bytes: 8,
                        quality: AudioQuality {
                            level: QualityLevel::High,
                            format: Some("mp3".to_string()),
                            bitrate_kbps: Some(320),
                            sample_rate_hz: None,
                            channels: None,
                        },
                    })
                })
                .await
                .map_err(|_| AppError::internal("synthetic download task failed"))?
            })
        }
    }

    fn track(id: &str) -> Track {
        Track {
            id: SourceTrackId::new(MusicSource::Netease, id).expect("track ID"),
            title: "Track".to_string(),
            artists: vec![ArtistSummary {
                id: SourceId::new(MusicSource::Netease, "artist").expect("artist ID"),
                name: "Artist".to_string(),
            }],
            album: None,
            duration_ms: 1_000,
            qualities: Vec::new(),
            availability: Availability::Available,
            introduction: None,
        }
    }

    fn manager(root: &Path, limit: usize, executor: Arc<StubExecutor>) -> Arc<DownloadManager> {
        DownloadManager::with_executor(
            Arc::new(Database::in_memory().expect("database")),
            root.to_path_buf(),
            limit,
            executor,
        )
        .expect("download manager")
    }

    fn wait_until(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !predicate() {
            assert!(Instant::now() < deadline, "condition timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn state(manager: &DownloadManager, id: u64) -> DownloadState {
        manager.store.get(id).expect("job").state
    }

    #[test]
    fn pause_resume_preserves_partial_bytes_and_emits_ordered_events() {
        let root = TestDir::new("pause-resume");
        let executor = StubExecutor::new();
        let manager = manager(&root.0, 1, Arc::clone(&executor));
        let versions = Arc::new(Mutex::new(Vec::new()));
        let event_versions = Arc::clone(&versions);
        manager.set_event_sink(Arc::new(move |event| {
            event_versions
                .lock()
                .expect("event versions")
                .push(event.version);
        }));
        let job = manager
            .start(track("123"), QualityLevel::Lossless)
            .expect("start");
        wait_until(|| manager.store.get(job.id).expect("job").downloaded_bytes == 4);
        manager
            .store
            .progress(job.id, 0, Some(8))
            .expect("simulate a stale throttled offset");
        manager.pause(job.id).expect("pause");
        wait_until(|| {
            state(&manager, job.id) == DownloadState::Paused && manager.attempt(job.id).is_none()
        });
        wait_until(|| manager.store.get(job.id).expect("paused").downloaded_bytes == 4);
        assert_eq!(
            manager.store.get(job.id).expect("paused").downloaded_bytes,
            4
        );
        manager.resume(job.id).expect("resume");
        wait_until(|| executor.attempts.lock().expect("attempts").len() == 2);
        assert_eq!(executor.offsets.lock().expect("offsets")[1], 4);
        executor.open_gate();
        wait_until(|| state(&manager, job.id) == DownloadState::Completed);
        let completed = manager.store.get(job.id).expect("completed");
        let file_name = completed.file_name.expect("file name");
        assert_eq!(fs::read(root.0.join(file_name)).expect("file"), DATA);
        let versions = versions.lock().expect("event versions");
        assert!(versions.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn concurrency_is_bounded_and_queued_jobs_can_be_cancelled() {
        let root = TestDir::new("concurrency");
        let executor = StubExecutor::new();
        let manager = manager(&root.0, 2, Arc::clone(&executor));
        let first = manager
            .start(track("1"), QualityLevel::High)
            .expect("first");
        let second = manager
            .start(track("2"), QualityLevel::High)
            .expect("second");
        let third = manager
            .start(track("3"), QualityLevel::High)
            .expect("third");
        wait_until(|| executor.active.load(Ordering::SeqCst) == 2);
        assert_eq!(state(&manager, third.id), DownloadState::Queued);
        manager.cancel(third.id).expect("cancel queued");
        assert_eq!(state(&manager, third.id), DownloadState::Cancelled);
        manager.cancel(first.id).expect("cancel first");
        manager.cancel(second.id).expect("cancel second");
        wait_until(|| executor.active.load(Ordering::SeqCst) == 0);
        wait_until(|| manager.attempt(first.id).is_none() && manager.attempt(second.id).is_none());
        assert_eq!(executor.max_active.load(Ordering::SeqCst), 2);
        wait_until(|| {
            !partial_path(&root.0, first.id).exists() && !partial_path(&root.0, second.id).exists()
        });
        assert!(!partial_path(&root.0, first.id).exists());
        assert!(!partial_path(&root.0, second.id).exists());
    }

    #[test]
    fn retry_resumes_a_failed_partial_download() {
        let root = TestDir::new("retry");
        let executor = StubExecutor::new();
        executor.failures.store(1, Ordering::SeqCst);
        executor.open_gate();
        let manager = manager(&root.0, 1, Arc::clone(&executor));
        let job = manager
            .start(track("9"), QualityLevel::High)
            .expect("start");
        wait_until(|| state(&manager, job.id) == DownloadState::Failed);
        assert_eq!(
            manager.store.get(job.id).expect("failed").downloaded_bytes,
            4
        );
        manager.retry(job.id).expect("retry");
        wait_until(|| state(&manager, job.id) == DownloadState::Completed);
        assert_eq!(
            executor.offsets.lock().expect("offsets").as_slice(),
            &[0, 4]
        );
    }

    #[test]
    fn restart_recovers_interrupted_state_and_actual_partial_length() {
        let root = TestDir::new("restart");
        let database_path = root.0.join("downloads.db");
        let job_id = {
            let database = Arc::new(Database::open(&database_path).expect("database"));
            let store = DownloadStore::new(database);
            let job = store
                .create(track("10"), QualityLevel::High, &root.0)
                .expect("create");
            store.mark_downloading(job.id).expect("start");
            fs::create_dir_all(root.0.join(".part")).expect("partial directory");
            fs::write(partial_path(&root.0, job.id), &DATA[..4]).expect("partial");
            job.id
        };
        let executor = StubExecutor::new();
        executor.open_gate();
        let manager = DownloadManager::with_executor(
            Arc::new(Database::open(&database_path).expect("reopen")),
            root.0.clone(),
            1,
            executor.clone(),
        )
        .expect("restart manager");
        let paused = manager.store.get(job_id).expect("paused");
        assert_eq!(paused.state, DownloadState::Paused);
        assert_eq!(paused.downloaded_bytes, 4);
        manager.resume(job_id).expect("resume after restart");
        wait_until(|| state(&manager, job_id) == DownloadState::Completed);
        assert_eq!(executor.offsets.lock().expect("offsets").as_slice(), &[4]);
    }

    #[test]
    fn changing_the_default_directory_does_not_move_existing_jobs() {
        let root = TestDir::new("change-directory");
        let next_root = root.0.join("next");
        let executor = StubExecutor::new();
        let database = Arc::new(Database::in_memory().expect("database"));
        let manager =
            DownloadManager::with_executor(Arc::clone(&database), root.0.clone(), 1, executor)
                .expect("manager");
        let existing = manager
            .start(track("20"), QualityLevel::High)
            .expect("existing job");
        manager.pause(existing.id).expect("pause existing");
        wait_until(|| manager.attempt(existing.id).is_none());
        manager
            .set_directory(next_root.clone())
            .expect("change directory");
        assert_eq!(
            manager.store.get(existing.id).expect("existing").directory,
            root.0.to_string_lossy()
        );
        let next = manager
            .start(track("21"), QualityLevel::High)
            .expect("next job");
        assert_eq!(
            manager.store.get(next.id).expect("next").directory,
            next_root.to_string_lossy()
        );
        assert_eq!(
            manager.settings().expect("settings").directory,
            next.directory
        );
        manager.pause(next.id).expect("pause next");
        wait_until(|| manager.attempt(next.id).is_none());
        let restored =
            DownloadManager::with_executor(database, root.0.clone(), 1, StubExecutor::new())
                .expect("restored manager");
        assert_eq!(
            restored.settings().expect("restored settings").directory,
            next.directory
        );
    }

    #[test]
    fn default_download_directory_follows_a_relocated_portable_install() {
        let first_root = TestDir::new("portable-first");
        let second_root = TestDir::new("portable-second");
        let database = Arc::new(Database::in_memory().expect("database"));
        let manager = DownloadManager::with_executor(
            Arc::clone(&database),
            first_root.0.clone(),
            1,
            StubExecutor::new(),
        )
        .expect("first manager");

        manager
            .set_directory(first_root.0.clone())
            .expect("save portable default");
        assert_eq!(
            manager.store.saved_directory().expect("saved directory"),
            Some(PathBuf::from(PORTABLE_DOWNLOAD_DIRECTORY))
        );
        drop(manager);

        let relocated =
            DownloadManager::with_executor(database, second_root.0.clone(), 1, StubExecutor::new())
                .expect("relocated manager");
        assert_eq!(
            relocated.settings().expect("relocated settings").directory,
            second_root.0.to_string_lossy()
        );
    }

    #[test]
    fn download_directory_failures_preserve_saved_settings() {
        let root = TestDir::new("directory-failure");
        let executor = StubExecutor::new();
        let database = Arc::new(Database::in_memory().expect("database"));
        let manager =
            DownloadManager::with_executor(Arc::clone(&database), root.0.clone(), 1, executor)
                .expect("download manager");

        let relative_error = manager
            .set_directory(PathBuf::from("relative-downloads"))
            .expect_err("relative directory rejected");
        assert_eq!(relative_error.kind, AppErrorKind::InvalidInput);

        let blocked = root.0.join("blocked");
        fs::write(&blocked, b"not a directory").expect("blocked directory");
        let write_error = manager
            .set_directory(blocked)
            .expect_err("directory write rejected");
        assert_eq!(write_error.kind, AppErrorKind::Storage);

        assert_eq!(
            manager.settings().expect("settings").directory,
            root.0.to_string_lossy()
        );
    }

    #[test]
    fn partial_files_stay_in_the_job_directory_and_fail_closed() {
        let root = TestDir::new("partial-safety");
        let store = DownloadStore::new(Arc::new(Database::in_memory().expect("database")));
        let job = store
            .create(track("partial-safety"), QualityLevel::High, &root.0)
            .expect("job");
        let partial = partial_path(&root.0, job.id);
        assert_eq!(partial.parent(), Some(root.0.join(".part").as_path()));

        prepare_partial(&partial, 4).expect("reset missing partial file");
        assert!(fs::metadata(&partial).expect("partial metadata").is_file());
        assert_eq!(fs::metadata(&partial).expect("partial length").len(), 0);

        let blocked_parent = root.0.join("blocked").join("child.part");
        fs::write(root.0.join("blocked"), b"not a directory").expect("blocked parent");
        let error = prepare_partial(&blocked_parent, 0).expect_err("partial write failure");
        assert_eq!(error.kind, AppErrorKind::Storage);
        assert!(!blocked_parent.exists());
    }

    #[test]
    fn speed_limit_persists_and_validates_the_supported_range() {
        let root = TestDir::new("speed-limit");
        let executor = StubExecutor::new();
        let database = Arc::new(Database::in_memory().expect("database"));
        let manager =
            DownloadManager::with_executor(Arc::clone(&database), root.0.clone(), 1, executor)
                .expect("manager");

        assert_eq!(
            manager
                .settings()
                .expect("initial settings")
                .speed_limit_bytes_per_second,
            0
        );
        let settings = manager
            .set_speed_limit(2 * 1024 * 1024)
            .expect("set speed limit");
        assert_eq!(settings.speed_limit_bytes_per_second, 2 * 1024 * 1024);
        assert_eq!(
            manager
                .settings()
                .expect("updated settings")
                .speed_limit_bytes_per_second,
            2 * 1024 * 1024
        );
        let error = manager
            .set_speed_limit(1024)
            .expect_err("speed limit below range");
        assert_eq!(error.kind, AppErrorKind::InvalidInput);

        let restored =
            DownloadManager::with_executor(database, root.0.clone(), 1, StubExecutor::new())
                .expect("restored manager");
        assert_eq!(
            restored
                .settings()
                .expect("restored settings")
                .speed_limit_bytes_per_second,
            2 * 1024 * 1024
        );
    }

    #[test]
    fn completion_uses_unique_readable_names_and_safe_file_locations() {
        let root = TestDir::new("collision");
        let store = DownloadStore::new(Arc::new(Database::in_memory().expect("database")));
        let job = store
            .create(track("30"), QualityLevel::High, &root.0)
            .expect("job");
        assert_eq!(
            location_for_job(&job).expect("directory"),
            (root.0.clone(), false)
        );
        fs::create_dir_all(&root.0).expect("download root");
        let quality = AudioQuality {
            level: QualityLevel::High,
            format: Some("mp3".to_string()),
            bitrate_kbps: Some(320),
            sample_rate_hz: None,
            channels: None,
        };
        let file_name = download_file_name(&job, &quality);
        assert_eq!(file_name, "Artist - Track.mp3");
        fs::write(root.0.join(&file_name), b"original").expect("existing file");
        let source = partial_path(&root.0, job.id);
        fs::create_dir_all(source.parent().expect("partial parent")).expect("partial directory");
        fs::write(&source, DATA).expect("partial file");
        let completed_name =
            move_to_unique_destination(&source, &root.0, &file_name).expect("unique destination");
        assert_eq!(completed_name, "Artist - Track (2).mp3");
        assert_eq!(
            fs::read(root.0.join(file_name)).expect("original file"),
            b"original"
        );
        assert_eq!(
            fs::read(root.0.join(&completed_name)).expect("completed file"),
            DATA
        );
        let completed = store
            .complete(job.id, 8, &quality, &completed_name)
            .expect("complete")
            .expect("completed job");
        assert_eq!(
            location_for_job(&completed).expect("file location"),
            (root.0.join(&completed_name), true)
        );
        let mut invalid = completed;
        invalid.file_name = Some("../outside.mp3".to_string());
        assert!(location_for_job(&invalid).is_err());
    }

    #[test]
    fn clearing_finished_records_does_not_delete_completed_files() {
        let root = TestDir::new("clear-finished");
        let executor = StubExecutor::new();
        executor.open_gate();
        let manager = manager(&root.0, 1, executor);
        let job = manager
            .start(track("finished"), QualityLevel::High)
            .expect("start");
        wait_until(|| state(&manager, job.id) == DownloadState::Completed);
        let completed = manager.store.get(job.id).expect("completed job");
        let file = root
            .0
            .join(completed.file_name.expect("completed file name"));

        assert_eq!(manager.clear_finished().expect("clear records"), 1);
        assert!(manager.list().expect("list").is_empty());
        assert_eq!(fs::read(file).expect("completed file remains"), DATA);
    }

    #[test]
    fn file_stems_replace_windows_reserved_characters_and_names() {
        let store = DownloadStore::new(Arc::new(Database::in_memory().expect("database")));
        let mut reserved = track("reserved");
        reserved.title = "CON".to_string();
        reserved.artists.clear();
        let reserved = store
            .create(reserved, QualityLevel::High, Path::new("downloads"))
            .expect("reserved job");
        assert_eq!(download_file_stem(&reserved), "_CON");
        let mut invalid = track("invalid");
        invalid.title = "A/B:*?".to_string();
        invalid.artists.clear();
        let invalid = store
            .create(invalid, QualityLevel::High, Path::new("downloads"))
            .expect("invalid name job");
        assert_eq!(download_file_stem(&invalid), "A_B___");
    }
}
