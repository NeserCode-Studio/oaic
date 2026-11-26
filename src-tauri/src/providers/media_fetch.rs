use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use reqwest::header::{HeaderValue, CONTENT_RANGE, RANGE};

use crate::{
    diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger},
    domain::{AppError, AppErrorKind, MusicSource, SourceTrackId},
    storage::{ensure_space, DEFAULT_CACHE_CAPACITY_BYTES},
};

use super::{
    async_util::{run_cancellable, sleep_until, Race},
    CancellationToken, ResolvedMedia,
};

const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_MEDIA_BYTES: u64 = DEFAULT_CACHE_CAPACITY_BYTES;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct MediaRateLimiter {
    state: Arc<Mutex<RateLimiterState>>,
}

#[derive(Debug)]
struct RateLimiterState {
    bytes_per_second: u64,
    available_bytes: u128,
    last_refill: Instant,
}

impl MediaRateLimiter {
    pub fn new(bytes_per_second: u64) -> Self {
        Self {
            state: Arc::new(Mutex::new(RateLimiterState {
                bytes_per_second,
                available_bytes: 0,
                last_refill: Instant::now(),
            })),
        }
    }

    pub fn bytes_per_second(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .bytes_per_second
    }

    pub fn set_bytes_per_second(&self, bytes_per_second: u64) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.bytes_per_second = bytes_per_second;
        state.available_bytes = 0;
        state.last_refill = Instant::now();
    }

    pub async fn wait_for(&self, bytes: u64, cancellation: &CancellationToken) -> bool {
        if bytes == 0 {
            return true;
        }
        loop {
            let now = Instant::now();
            let deadline = {
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                let rate = state.bytes_per_second;
                if rate == 0 {
                    return true;
                }
                refill(&mut state, now, rate);
                if state.available_bytes >= u128::from(bytes) {
                    state.available_bytes -= u128::from(bytes);
                    None
                } else {
                    let missing = u128::from(bytes) - state.available_bytes;
                    Some(now + wait_duration(missing, rate))
                }
            };
            let Some(deadline) = deadline else {
                return true;
            };
            if !sleep_until(deadline, cancellation).await {
                return false;
            }
        }
    }
}

fn refill(state: &mut RateLimiterState, now: Instant, rate: u64) {
    let elapsed = now.saturating_duration_since(state.last_refill);
    let refill = (u128::from(rate) * elapsed.as_nanos()) / 1_000_000_000;
    state.available_bytes = (state.available_bytes + refill).min(u128::from(rate));
    state.last_refill = now;
}

fn wait_duration(missing: u128, rate: u64) -> Duration {
    let nanos = missing.saturating_mul(1_000_000_000) / u128::from(rate);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaRange {
    pub start: u64,
    pub end: Option<u64>,
}

impl MediaRange {
    pub fn new(start: u64, end: Option<u64>) -> Result<Self, AppError> {
        if end.is_some_and(|end| end < start) {
            return Err(AppError::invalid_input(
                "media range end must not precede start",
            ));
        }
        Ok(Self { start, end })
    }

    fn header_value(self) -> HeaderValue {
        let value = match self.end {
            Some(end) => format!("bytes={}-{}", self.start, end),
            None => format!("bytes={}-", self.start),
        };
        HeaderValue::from_str(&value).expect("valid ASCII range header")
    }

    fn expected_len(self) -> Option<u64> {
        self.end.map(|end| end.saturating_sub(self.start) + 1)
    }
}

#[derive(Debug, Clone)]
pub struct MediaFetchOptions {
    pub range: Option<MediaRange>,
    pub cancellation: CancellationToken,
    pub timeout: Duration,
}

impl Default for MediaFetchOptions {
    fn default() -> Self {
        Self {
            range: None,
            cancellation: CancellationToken::default(),
            timeout: DEFAULT_FETCH_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct MediaFetchPolicy {
    max_bytes: u64,
}

impl Default for MediaFetchPolicy {
    fn default() -> Self {
        Self {
            max_bytes: MAX_MEDIA_BYTES,
        }
    }
}

#[derive(Debug)]
struct TemporaryMediaFile {
    path: PathBuf,
    file: Option<fs::File>,
    remove_on_drop: bool,
}

impl TemporaryMediaFile {
    fn create(root: &Path) -> Result<Self, AppError> {
        let directory = root.join("tmp");
        fs::create_dir_all(&directory)?;
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!("media-{}-{sequence}.tmp", std::process::id()));
        let file = fs::File::create(&path)?;
        Ok(Self {
            path,
            file: Some(file),
            remove_on_drop: true,
        })
    }

    fn sync(mut self) -> Result<Self, AppError> {
        if let Some(file) = self.file.as_mut() {
            file.sync_all()?;
        }
        Ok(self)
    }

    fn finish(mut self) -> Self {
        self.file = None;
        self
    }
}

impl Drop for TemporaryMediaFile {
    fn drop(&mut self) {
        self.file = None;
        if self.remove_on_drop {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Debug)]
pub struct FetchedMedia {
    track_id: SourceTrackId,
    temporary: TemporaryMediaFile,
    size_bytes: u64,
    range: Option<MediaRange>,
}

impl FetchedMedia {
    #[cfg(test)]
    pub(crate) fn from_path_for_test(track_id: SourceTrackId, path: PathBuf) -> Self {
        let size_bytes = fs::metadata(&path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        Self {
            track_id,
            temporary: TemporaryMediaFile {
                path,
                file: None,
                remove_on_drop: true,
            },
            size_bytes,
            range: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.temporary.path
    }

    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    pub fn range(&self) -> Option<MediaRange> {
        self.range
    }

    pub fn track_id(&self) -> &SourceTrackId {
        &self.track_id
    }

    pub(crate) fn persist_into(mut self, destination: &Path) -> Result<(), Box<(AppError, Self)>> {
        self.temporary.file = None;
        if let Err(error) = fs::rename(&self.temporary.path, destination) {
            return Err(Box::new((AppError::from(error), self)));
        }
        self.temporary.remove_on_drop = false;
        Ok(())
    }
}

pub struct MediaFetchService {
    client: reqwest::Client,
    root: PathBuf,
    policy: MediaFetchPolicy,
    logger: Option<Arc<RuntimeLogger>>,
}

pub type MediaProgressCallback = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

impl MediaFetchService {
    pub fn new(
        root: impl Into<PathBuf>,
        logger: Option<Arc<RuntimeLogger>>,
    ) -> Result<Self, AppError> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| media_internal_error())?;
        Ok(Self::with_client(root, client, logger))
    }

    fn with_client(
        root: impl Into<PathBuf>,
        client: reqwest::Client,
        logger: Option<Arc<RuntimeLogger>>,
    ) -> Self {
        Self {
            client,
            root: root.into(),
            policy: MediaFetchPolicy::default(),
            logger,
        }
    }

    pub async fn fetch(
        &self,
        media: &ResolvedMedia,
        options: MediaFetchOptions,
    ) -> Result<FetchedMedia, AppError> {
        let started = Instant::now();
        let source = media.track_id.source;
        let range = options.range;
        let expected = fetch_expected_len(media, range, self.policy.max_bytes)?;
        let mut temporary = TemporaryMediaFile::create(&self.root)?;
        let progress = Arc::new(AtomicU64::new(0));
        let worker_progress = Arc::clone(&progress);
        let max_bytes = self.policy.max_bytes;
        let mut request = self.client.get(media.url.as_str());
        if let Some(range) = range {
            request = request.header(RANGE, range.header_value());
        }
        let track_id = media.track_id.clone();
        let deadline = started + options.timeout;

        let result = run_cancellable(
            async move {
                let response = request
                    .send()
                    .await
                    .map_err(|error| request_transport_error(source, error))?;
                let metadata = validate_response(source, &response, range)?;
                let expected = metadata.expected.or(expected);
                let mut response = response;
                let mut written = 0_u64;
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|error| request_stream_error(source, error))?
                {
                    let chunk_len = u64::try_from(chunk.len()).unwrap_or(u64::MAX);
                    let next_written = written.checked_add(chunk_len).ok_or_else(too_large)?;
                    if next_written > max_bytes {
                        return Err(too_large());
                    }
                    if let Some(expected) = metadata.expected {
                        if next_written > expected {
                            return Err(content_range_error(source));
                        }
                    }
                    let file = temporary.file.as_mut().ok_or_else(media_storage_error)?;
                    file.write_all(&chunk)?;
                    written = next_written;
                    worker_progress.store(written, Ordering::Release);
                }
                if let Some(expected) = expected {
                    if written != expected {
                        return Err(content_range_error(source));
                    }
                }
                if written == 0 {
                    return Err(empty_media_error(source));
                }
                let temporary = temporary.sync()?;
                Ok(FetchedMedia {
                    track_id,
                    temporary: temporary.finish(),
                    size_bytes: written,
                    range,
                })
            },
            deadline,
            &options.cancellation,
        )
        .await;

        match result {
            Race::Ready(Ok(fetched)) => {
                self.log_fetch(source, range, Some(fetched.size_bytes), None, started);
                Ok(fetched)
            }
            Race::Ready(Err(error)) => {
                self.log_fetch(
                    source,
                    range,
                    Some(progress.load(Ordering::Acquire)),
                    Some(&error),
                    started,
                );
                Err(error)
            }
            Race::TimedOut => {
                let error = fetch_timeout(source);
                self.log_fetch(
                    source,
                    range,
                    Some(progress.load(Ordering::Acquire)),
                    Some(&error),
                    started,
                );
                Err(error)
            }
            Race::Cancelled => {
                let error = cancelled_error(source);
                self.log_fetch(
                    source,
                    range,
                    Some(progress.load(Ordering::Acquire)),
                    Some(&error),
                    started,
                );
                Err(error)
            }
        }
    }

    pub async fn fetch_into(
        &self,
        media: &ResolvedMedia,
        destination: &Path,
        offset: u64,
        cancellation: CancellationToken,
        progress_callback: MediaProgressCallback,
    ) -> Result<u64, AppError> {
        self.fetch_into_with_rate(
            media,
            destination,
            offset,
            cancellation,
            progress_callback,
            None,
        )
        .await
    }

    pub async fn fetch_into_with_rate(
        &self,
        media: &ResolvedMedia,
        destination: &Path,
        offset: u64,
        cancellation: CancellationToken,
        progress_callback: MediaProgressCallback,
        rate_limiter: Option<MediaRateLimiter>,
    ) -> Result<u64, AppError> {
        let started = Instant::now();
        let source = media.track_id.source;
        let range = if offset > 0 {
            Some(MediaRange::new(offset, None)?)
        } else {
            None
        };
        if media
            .size_bytes
            .is_some_and(|total| offset > total || total > self.policy.max_bytes)
        {
            return Err(too_large());
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        ensure_space(
            destination.parent().unwrap_or_else(|| Path::new(".")),
            offset,
            media.size_bytes,
        )?;
        let mut options = fs::OpenOptions::new();
        options.create(true).write(true);
        if offset == 0 {
            options.truncate(true);
        } else {
            options.append(true);
        }
        let mut file = options.open(destination)?;
        if file.metadata()?.len() != offset {
            return Err(AppError::invalid_input(
                "download offset does not match the partial file",
            ));
        }
        if media.size_bytes == Some(offset) {
            file.sync_all()?;
            progress_callback(offset, Some(offset));
            return Ok(offset);
        }

        let mut request = self.client.get(media.url.as_str());
        if let Some(range) = range {
            request = request.header(RANGE, range.header_value());
        }
        let deadline = started + DEFAULT_FETCH_TIMEOUT;
        let transfer_progress = Arc::new(AtomicU64::new(offset));
        let worker_progress = Arc::clone(&transfer_progress);
        let max_bytes = self.policy.max_bytes;
        let media_size = media.size_bytes;
        let rate_cancellation = cancellation.clone();
        let result = run_cancellable(
            async move {
                let response = request
                    .send()
                    .await
                    .map_err(|error| request_transport_error(source, error))?;
                let metadata = validate_response(source, &response, range)?;
                if let (Some(known), Some(actual)) = (media_size, metadata.total) {
                    if known != actual {
                        return Err(content_range_error(source));
                    }
                }
                let total = metadata.total.or(media_size);
                ensure_space(
                    destination.parent().unwrap_or_else(|| Path::new(".")),
                    offset,
                    total,
                )?;
                let expected = match range {
                    Some(_) => metadata.expected,
                    None => metadata.expected.or(media_size),
                };
                let mut response = response;
                let mut received = 0_u64;
                let mut written = offset;
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|error| request_stream_error(source, error))?
                {
                    let chunk_len = u64::try_from(chunk.len()).unwrap_or(u64::MAX);
                    received = received.checked_add(chunk_len).ok_or_else(too_large)?;
                    written = written.checked_add(chunk_len).ok_or_else(too_large)?;
                    if written > max_bytes || total.is_some_and(|total| written > total) {
                        return Err(too_large());
                    }
                    if expected.is_some_and(|expected| received > expected) {
                        return Err(content_range_error(source));
                    }
                    if let Some(rate_limiter) = rate_limiter.as_ref() {
                        if !rate_limiter.wait_for(chunk_len, &rate_cancellation).await {
                            return Err(cancelled_error(source));
                        }
                    }
                    file.write_all(&chunk)?;
                    worker_progress.store(written, Ordering::Release);
                    progress_callback(written, total);
                }
                if expected.is_some_and(|expected| received != expected)
                    || total.is_some_and(|total| written != total)
                {
                    return Err(content_range_error(source));
                }
                if written == 0 {
                    return Err(empty_media_error(source));
                }
                file.sync_all()?;
                Ok(written)
            },
            deadline,
            &cancellation,
        )
        .await;

        match result {
            Race::Ready(Ok(size)) => {
                self.log_fetch(source, range, Some(size), None, started);
                Ok(size)
            }
            Race::Ready(Err(error)) => {
                self.log_fetch(
                    source,
                    range,
                    Some(transfer_progress.load(Ordering::Acquire)),
                    Some(&error),
                    started,
                );
                Err(error)
            }
            Race::TimedOut => {
                let error = fetch_timeout(source);
                self.log_fetch(
                    source,
                    range,
                    Some(transfer_progress.load(Ordering::Acquire)),
                    Some(&error),
                    started,
                );
                Err(error)
            }
            Race::Cancelled => {
                let error = cancelled_error(source);
                self.log_fetch(
                    source,
                    range,
                    Some(transfer_progress.load(Ordering::Acquire)),
                    Some(&error),
                    started,
                );
                Err(error)
            }
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    fn log_fetch(
        &self,
        source: MusicSource,
        range: Option<MediaRange>,
        size_bytes: Option<u64>,
        error: Option<&AppError>,
        started: Instant,
    ) {
        let Some(logger) = &self.logger else {
            return;
        };
        let level = if error.is_some() {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        let range_text = range
            .map(|range| {
                format!(
                    "{}-{}",
                    range.start,
                    range
                        .end
                        .map_or_else(|| "*".to_string(), |end| end.to_string())
                )
            })
            .unwrap_or_else(|| "full".to_string());
        let message = format!(
            "media fetch completed: range={range_text}, bytes={}",
            size_bytes.unwrap_or(0)
        );
        let mut record = LogRecord::new(level, "media.fetch", message)
            .with_request(source.to_string(), "fetch-media");
        record.endpoint = Some("fetch-media".to_string());
        record.method = Some("GET".to_string());
        record.latency_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        record.error_code = error.map(|error| error.code.clone());
        record.error_kind = error.map(|error| format!("{:?}", error.kind));
        let _ = logger.record(record);
    }
}

fn fetch_expected_len(
    media: &ResolvedMedia,
    range: Option<MediaRange>,
    max_bytes: u64,
) -> Result<Option<u64>, AppError> {
    let expected = match range {
        Some(range) => range.expected_len(),
        None => media.size_bytes,
    };
    if expected.is_some_and(|expected| expected > max_bytes) {
        return Err(too_large());
    }
    Ok(expected)
}

struct ResponseMetadata {
    expected: Option<u64>,
    total: Option<u64>,
}

fn validate_response(
    source: MusicSource,
    response: &reqwest::Response,
    requested: Option<MediaRange>,
) -> Result<ResponseMetadata, AppError> {
    let status = response.status().as_u16();
    if let Some(error) = http_status_error(source, status) {
        return Err(error);
    }
    if status != 200 && status != 206 {
        return Err(content_range_error(source));
    }
    let partial = status == 206;
    if requested.is_some() != partial {
        return Err(content_range_error(source));
    }
    let (expected, total) = match requested {
        Some(range) => {
            let content_range = response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| content_range_error(source))?;
            let (actual, total) = parse_content_range(source, content_range)?;
            if actual.start != range.start {
                return Err(content_range_error(source));
            }
            if let Some(expected_end) = range.end {
                if actual.end != Some(expected_end) {
                    return Err(content_range_error(source));
                }
            }
            (Some(actual.expected_len().unwrap_or(0)), total)
        }
        None => (response.content_length(), response.content_length()),
    };
    if let (Some(expected), Some(content_length)) = (expected, response.content_length()) {
        if expected != content_length {
            return Err(content_range_error(source));
        }
    }
    Ok(ResponseMetadata { expected, total })
}

fn parse_content_range(
    source: MusicSource,
    value: &str,
) -> Result<(MediaRange, Option<u64>), AppError> {
    let invalid = || content_range_error(source);
    let value = value.trim();
    let Some(value) = value.strip_prefix("bytes ") else {
        return Err(invalid());
    };
    let Some((range, total)) = value.split_once('/') else {
        return Err(invalid());
    };
    let Some((start, end)) = range.split_once('-') else {
        return Err(invalid());
    };
    let start = start.trim().parse::<u64>().map_err(|_| invalid())?;
    let end = end.trim().parse::<u64>().map_err(|_| invalid())?;
    let total = match total.trim() {
        "*" => None,
        value => Some(value.parse::<u64>().map_err(|_| invalid())?),
    };
    if total.is_some_and(|total| total <= end) {
        return Err(invalid());
    }
    Ok((
        MediaRange::new(start, Some(end)).map_err(|_| invalid())?,
        total,
    ))
}

fn http_status_error(source: MusicSource, status: u16) -> Option<AppError> {
    let (kind, code, message) = match status {
        300..=399 => (
            AppErrorKind::Protocol,
            "media_fetch_redirect_rejected",
            "media redirects are not allowed",
        ),
        401 => (
            AppErrorKind::Unauthorized,
            "media_fetch_unauthorized",
            "media request is not authorized",
        ),
        403 => (
            AppErrorKind::Forbidden,
            "media_fetch_forbidden",
            "media access is forbidden",
        ),
        404 => (
            AppErrorKind::NotFound,
            "media_fetch_not_found",
            "media is unavailable",
        ),
        429 => (
            AppErrorKind::RateLimited,
            "media_fetch_rate_limited",
            "media request is rate limited",
        ),
        500..=599 => (
            AppErrorKind::Unavailable,
            "media_fetch_unavailable",
            "media provider is unavailable",
        ),
        _ => return None,
    };
    Some(AppError::new(kind, code, message).with_provider(source))
}

fn request_transport_error(source: MusicSource, error: reqwest::Error) -> AppError {
    let (kind, code) = if error.is_timeout() {
        (AppErrorKind::Timeout, "media_fetch_timeout")
    } else if error.is_connect() {
        (AppErrorKind::Unavailable, "media_fetch_connect_failed")
    } else if error.is_redirect() {
        (AppErrorKind::Protocol, "media_fetch_redirect_rejected")
    } else {
        (AppErrorKind::Unavailable, "media_fetch_unavailable")
    };
    AppError::new(kind, code, "media request failed").with_provider(source)
}

fn request_stream_error(source: MusicSource, error: reqwest::Error) -> AppError {
    let (kind, code) = if error.is_timeout() {
        (AppErrorKind::Timeout, "media_fetch_timeout")
    } else {
        (AppErrorKind::Unavailable, "media_fetch_stream_failed")
    };
    AppError::new(kind, code, "media transfer failed").with_provider(source)
}

fn fetch_timeout(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Timeout,
        "media_fetch_timeout",
        "media fetch timed out",
    )
    .with_provider(source)
}

fn cancelled_error(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Cancelled,
        "media_fetch_cancelled",
        "media fetch was cancelled",
    )
    .with_provider(source)
}

fn too_large() -> AppError {
    AppError::new(
        AppErrorKind::InvalidInput,
        "media_fetch_too_large",
        "media fetch exceeds the configured size limit",
    )
}

fn empty_media_error(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Protocol,
        "media_fetch_empty",
        "provider returned an empty media response",
    )
    .with_provider(source)
}

fn content_range_error(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Protocol,
        "media_content_range_invalid",
        "provider returned an invalid media range response",
    )
    .with_provider(source)
}

fn media_storage_error() -> AppError {
    AppError::storage("media temporary file operation failed")
}

fn media_internal_error() -> AppError {
    AppError::internal("media HTTP client could not be created")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{AudioQuality, QualityLevel};
    use crate::providers::media::MediaUrl;
    use crate::providers::test_support::{MockResponse, MockServer, RecordedRequest};
    use std::path::Path;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("project root")
                .join(".agent/tmp/media-fetch-tests")
                .join(format!("{name}-{}", std::process::id()));
            if root.exists() {
                fs::remove_dir_all(&root).expect("remove prior media fetch test directory");
            }
            fs::create_dir_all(&root).expect("create media fetch test directory");
            Self(root)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn media(url: &str) -> ResolvedMedia {
        ResolvedMedia {
            track_id: SourceTrackId::new(MusicSource::Netease, "123").expect("track ID"),
            url: MediaUrl::parse_unchecked(url),
            quality: AudioQuality {
                level: QualityLevel::Lossless,
                format: Some("flac".to_string()),
                bitrate_kbps: None,
                sample_rate_hz: None,
                channels: None,
            },
            requested_quality: QualityLevel::Lossless,
            attempted_qualities: Vec::new(),
            expires_at_ms: u64::MAX,
            size_bytes: None,
        }
    }

    fn service(directory: &TestDirectory) -> MediaFetchService {
        MediaFetchService::new(&directory.0, None).expect("media fetch service")
    }

    #[test]
    fn rate_limiter_delays_waits_and_supports_dynamic_changes() {
        let limiter = MediaRateLimiter::new(100_000);
        let cancellation = CancellationToken::default();
        let started = Instant::now();

        assert!(tauri::async_runtime::block_on(
            limiter.wait_for(1_000, &cancellation)
        ));
        assert!(started.elapsed() >= Duration::from_millis(10));

        limiter.set_bytes_per_second(0);
        assert!(tauri::async_runtime::block_on(
            limiter.wait_for(u64::MAX, &cancellation)
        ));

        cancellation.cancel();
        limiter.set_bytes_per_second(1_000);
        assert!(!tauri::async_runtime::block_on(
            limiter.wait_for(1, &cancellation)
        ));
    }

    fn header<'a>(request: &'a RecordedRequest, name: &str) -> Option<&'a str> {
        request
            .headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn fetches_full_media_and_removes_the_temporary_file_on_drop() {
        let server = MockServer::start(MockResponse::bytes(200, b"audio-bytes", Vec::new()));
        let directory = TestDirectory::new("full");
        let service = service(&directory);
        let media = media(&server.url());
        let fetched =
            tauri::async_runtime::block_on(service.fetch(&media, MediaFetchOptions::default()))
                .expect("fetch full media");
        assert!(fetched.path().exists());
        assert_eq!(
            fs::read(fetched.path()).expect("read fetched media"),
            b"audio-bytes"
        );
        assert_eq!(fetched.size_bytes(), 11);
        assert_eq!(fetched.range(), None);
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert!(header(&requests[0], "Range").is_none());
        drop(fetched);
        assert!(fs::read_dir(directory.0.join("tmp"))
            .expect("read temporary directory")
            .next()
            .is_none());
    }

    #[test]
    fn sends_range_and_validates_partial_content() {
        let server = MockServer::start(MockResponse::bytes(
            206,
            b"partial-data",
            vec![
                ("Accept-Ranges", "bytes".to_string()),
                ("Content-Range", "bytes 4-15/32".to_string()),
            ],
        ));
        let directory = TestDirectory::new("range");
        let service = service(&directory);
        let media = media(&server.url());
        let options = MediaFetchOptions {
            range: Some(MediaRange::new(4, Some(15)).expect("valid range")),
            ..MediaFetchOptions::default()
        };
        let fetched = tauri::async_runtime::block_on(service.fetch(&media, options))
            .expect("fetch media range");
        assert_eq!(
            fs::read(fetched.path()).expect("read range"),
            b"partial-data"
        );
        assert_eq!(
            fetched.range(),
            Some(MediaRange::new(4, Some(15)).expect("range"))
        );
        assert_eq!(fetched.size_bytes(), 12);
        let requests = server.requests();
        assert_eq!(header(&requests[0], "Range"), Some("bytes=4-15"));
    }

    #[test]
    fn resumable_fetch_appends_and_reports_total_progress() {
        let server = MockServer::start(MockResponse::bytes(
            206,
            b"partial-data",
            vec![("Content-Range", "bytes 4-15/16".to_string())],
        ));
        let directory = TestDirectory::new("resume-download");
        let service = service(&directory);
        let mut media = media(&server.url());
        media.size_bytes = Some(16);
        let destination = directory.0.join("resume.part");
        fs::write(&destination, b"0123").expect("seed partial download");
        let updates = Arc::new(std::sync::Mutex::new(Vec::new()));
        let callback_updates = Arc::clone(&updates);
        let size = tauri::async_runtime::block_on(service.fetch_into(
            &media,
            &destination,
            4,
            CancellationToken::default(),
            Arc::new(move |written, total| {
                callback_updates
                    .lock()
                    .expect("progress updates")
                    .push((written, total));
            }),
        ))
        .expect("resume download");
        assert_eq!(size, 16);
        assert_eq!(
            fs::read(destination).expect("read completed download"),
            b"0123partial-data"
        );
        assert_eq!(
            updates.lock().expect("progress updates").last(),
            Some(&(16, Some(16)))
        );
        assert_eq!(header(&server.requests()[0], "Range"), Some("bytes=4-"));
    }

    #[test]
    fn rate_limited_fetch_waits_for_the_configured_transfer_budget() {
        let server = MockServer::start(MockResponse::bytes(200, b"12345678", Vec::new()));
        let directory = TestDirectory::new("rate-limited-download");
        let service = service(&directory);
        let mut media = media(&server.url());
        media.size_bytes = Some(8);
        let destination = directory.0.join("rate-limited.part");
        let rate_limiter = MediaRateLimiter::new(80);
        let started = Instant::now();

        let size = tauri::async_runtime::block_on(service.fetch_into_with_rate(
            &media,
            &destination,
            0,
            CancellationToken::default(),
            Arc::new(|_, _| {}),
            Some(rate_limiter),
        ))
        .expect("rate limited download");

        assert_eq!(size, 8);
        assert_eq!(
            fs::read(&destination).expect("read rate limited download"),
            b"12345678"
        );
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn cancelling_a_resumable_fetch_preserves_the_partial_file() {
        let server = MockServer::start(MockResponse::bytes(
            206,
            b"rest",
            vec![("Content-Range", "bytes 4-7/8".to_string())],
        ));
        let directory = TestDirectory::new("preserve-download");
        let service = service(&directory);
        let mut media = media(&server.url());
        media.size_bytes = Some(8);
        let destination = directory.0.join("resume.part");
        fs::write(&destination, b"0123").expect("seed partial download");
        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let error = tauri::async_runtime::block_on(service.fetch_into(
            &media,
            &destination,
            4,
            cancellation,
            Arc::new(|_, _| {}),
        ))
        .expect_err("cancelled download");
        assert_eq!(error.kind, AppErrorKind::Cancelled);
        assert_eq!(
            fs::read(destination).expect("read preserved partial"),
            b"0123"
        );
    }

    #[test]
    fn rejects_a_full_response_for_a_range_request_and_cleans_up() {
        let server = MockServer::start(MockResponse::bytes(200, b"audio-bytes", Vec::new()));
        let directory = TestDirectory::new("range-mismatch");
        let service = service(&directory);
        let media = media(&server.url());
        let options = MediaFetchOptions {
            range: Some(MediaRange::new(0, Some(0)).expect("valid range")),
            ..MediaFetchOptions::default()
        };
        let error = tauri::async_runtime::block_on(service.fetch(&media, options))
            .expect_err("range request must return 206");
        assert_eq!(error.code, "media_content_range_invalid");
        assert_eq!(error.kind, AppErrorKind::Protocol);
        assert!(fs::read_dir(directory.0.join("tmp"))
            .expect("read temporary directory")
            .next()
            .is_none());
    }

    #[test]
    fn enforces_the_size_limit_and_cleans_up() {
        let server = MockServer::start(MockResponse::bytes(200, b"123456789", Vec::new()));
        let directory = TestDirectory::new("size");
        let mut service = service(&directory);
        service.policy.max_bytes = 8;
        let media = media(&server.url());
        let error =
            tauri::async_runtime::block_on(service.fetch(&media, MediaFetchOptions::default()))
                .expect_err("oversized media must fail");
        assert_eq!(error.code, "media_fetch_too_large");
        assert!(error.message.contains("size limit"));
        assert!(fs::read_dir(directory.0.join("tmp"))
            .expect("read temporary directory")
            .next()
            .is_none());
    }

    #[test]
    fn rejects_an_empty_media_response_and_cleans_up() {
        let server = MockServer::start(MockResponse::bytes(200, b"", Vec::new()));
        let directory = TestDirectory::new("empty");
        let service = service(&directory);
        let media = media(&server.url());
        let error =
            tauri::async_runtime::block_on(service.fetch(&media, MediaFetchOptions::default()))
                .expect_err("empty media must fail");
        assert_eq!(error.code, "media_fetch_empty");
        assert_eq!(error.kind, AppErrorKind::Protocol);
        assert!(fs::read_dir(directory.0.join("tmp"))
            .expect("read temporary directory")
            .next()
            .is_none());
    }

    #[test]
    fn cancellation_stops_the_fetch_and_cleans_up() {
        let server = MockServer::start(MockResponse::bytes(200, b"audio-bytes", Vec::new()));
        let directory = TestDirectory::new("cancelled");
        let service = service(&directory);
        let media = media(&server.url());
        let options = MediaFetchOptions::default();
        options.cancellation.cancel();
        let error = tauri::async_runtime::block_on(service.fetch(&media, options))
            .expect_err("cancelled media must fail");
        assert_eq!(error.code, "media_fetch_cancelled");
        assert_eq!(error.kind, AppErrorKind::Cancelled);
        assert!(server.requests().is_empty());
        assert!(fs::read_dir(directory.0.join("tmp"))
            .expect("read temporary directory")
            .next()
            .is_none());
    }

    #[test]
    fn provider_status_errors_do_not_expose_the_media_url() {
        let server = MockServer::start(MockResponse::bytes(403, b"forbidden", Vec::new()));
        let directory = TestDirectory::new("forbidden");
        let service = service(&directory);
        let media = media(&server.url());
        let error =
            tauri::async_runtime::block_on(service.fetch(&media, MediaFetchOptions::default()))
                .expect_err("forbidden media must fail");
        assert_eq!(error.code, "media_fetch_forbidden");
        assert_eq!(error.kind, AppErrorKind::Forbidden);
        assert!(!error.message.contains("127.0.0.1"));
        assert!(fs::read_dir(directory.0.join("tmp"))
            .expect("read temporary directory")
            .next()
            .is_none());
    }
}
