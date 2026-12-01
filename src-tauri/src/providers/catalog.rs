use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger},
    domain::{AppError, AppErrorKind, MusicSource, SourceTrackId},
    storage::{CacheNamespace, FileCache},
};

use super::{
    async_util::{join2, run_cancellable, sleep_until, CancellationToken, Race},
    MusicProvider, MvDetail, PageRequest, ProviderRegistry, RadioDetail, RecommendationFeed,
    SearchKind, SearchRequest, SearchResults, TrackComments,
};
use crate::domain::model::Lyrics;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const RETRY_DELAY: Duration = Duration::from_millis(150);
const FAILURE_THRESHOLD: u32 = 3;
const CIRCUIT_COOLDOWN: Duration = Duration::from_secs(30);
const MAX_COVER_BYTES: usize = 4 * 1024 * 1024;
const NETEASE_COVER_QUERY: &str = "param=400y400";
static REQUEST_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverImage {
    pub data_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSearchOutcome {
    pub source: MusicSource,
    pub results: Option<SearchResults>,
    pub error: Option<AppError>,
    pub attempts: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AggregateSearchResult {
    pub request_id: String,
    pub kind: SearchKind,
    pub outcomes: Vec<ProviderSearchOutcome>,
}

#[derive(Debug, Clone, Copy)]
struct SearchPolicy {
    timeout: Duration,
    retry_delay: Duration,
    max_attempts: u32,
    failure_threshold: u32,
    circuit_cooldown: Duration,
}

impl Default for SearchPolicy {
    fn default() -> Self {
        Self {
            timeout: REQUEST_TIMEOUT,
            retry_delay: RETRY_DELAY,
            max_attempts: 2,
            failure_threshold: FAILURE_THRESHOLD,
            circuit_cooldown: CIRCUIT_COOLDOWN,
        }
    }
}

#[derive(Debug)]
struct Circuit {
    policy: SearchPolicy,
    states: Mutex<BTreeMap<MusicSource, CircuitState>>,
}

#[derive(Debug, Clone, Copy)]
enum CircuitState {
    Closed { failures: u32 },
    Open { until: Instant },
    HalfOpen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CircuitPermit {
    Closed,
    HalfOpen,
}

impl Circuit {
    fn new(policy: SearchPolicy) -> Self {
        Self {
            policy,
            states: Mutex::new(BTreeMap::new()),
        }
    }

    fn admit(&self, source: MusicSource, now: Instant) -> Result<CircuitPermit, AppError> {
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state = states
            .entry(source)
            .or_insert(CircuitState::Closed { failures: 0 });
        match *state {
            CircuitState::Closed { .. } => Ok(CircuitPermit::Closed),
            CircuitState::Open { until } if until > now => Err(circuit_error(source)),
            CircuitState::Open { .. } => {
                *state = CircuitState::HalfOpen;
                Ok(CircuitPermit::HalfOpen)
            }
            CircuitState::HalfOpen => Err(circuit_error(source)),
        }
    }

    fn success(&self, source: MusicSource) {
        self.states
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(source, CircuitState::Closed { failures: 0 });
    }

    fn failure(&self, source: MusicSource, permit: CircuitPermit, now: Instant) {
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let failures = match states.get(&source) {
            Some(CircuitState::Closed { failures }) => failures + 1,
            _ => 1,
        };
        let state =
            if permit == CircuitPermit::HalfOpen || failures >= self.policy.failure_threshold {
                CircuitState::Open {
                    until: now + self.policy.circuit_cooldown,
                }
            } else {
                CircuitState::Closed { failures }
            };
        states.insert(source, state);
    }
}

pub struct CatalogService {
    registry: ProviderRegistry,
    circuit: Circuit,
    policy: SearchPolicy,
    logger: Option<Arc<RuntimeLogger>>,
    cache: Option<Arc<FileCache>>,
    cover_client: reqwest::Client,
}

impl CatalogService {
    pub fn new(logger: Arc<RuntimeLogger>, cache: Arc<FileCache>) -> Result<Self, AppError> {
        let mut registry = ProviderRegistry::default();
        registry.register(super::netease::NeteaseClient::new()?)?;
        registry.register(super::qq::QqClient::new()?)?;
        let mut service = Self::from_registry(registry, Some(logger));
        service.cache = Some(cache);
        service.cover_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| AppError::internal("failed to initialize cover client"))?;
        Ok(service)
    }

    pub(crate) fn from_registry(
        registry: ProviderRegistry,
        logger: Option<Arc<RuntimeLogger>>,
    ) -> Self {
        Self::with_policy(registry, logger, SearchPolicy::default())
    }

    fn with_policy(
        registry: ProviderRegistry,
        logger: Option<Arc<RuntimeLogger>>,
        policy: SearchPolicy,
    ) -> Self {
        Self {
            registry,
            circuit: Circuit::new(policy),
            policy,
            logger,
            cache: None,
            cover_client: reqwest::Client::new(),
        }
    }

    pub async fn search(
        &self,
        request: SearchRequest,
        cancellation: CancellationToken,
    ) -> AggregateSearchResult {
        self.search_with_id(request, next_request_id(), None, cancellation)
            .await
    }

    pub async fn search_with_id(
        &self,
        request: SearchRequest,
        request_id: String,
        sources: Option<&[MusicSource]>,
        cancellation: CancellationToken,
    ) -> AggregateSearchResult {
        let kind = request.kind;
        let providers = match sources {
            Some(sources) => sources
                .iter()
                .filter_map(|source| self.registry.get(*source).ok())
                .collect(),
            None => self.registry.providers(),
        };
        let mut tasks = Vec::with_capacity(providers.len());
        for provider in providers {
            let provider_request = request.clone();
            let provider_cancellation = cancellation.clone();
            let provider_request_id = request_id.clone();
            tasks.push(async move {
                self.search_provider(
                    provider,
                    provider_request,
                    &provider_request_id,
                    provider_cancellation,
                )
                .await
            });
        }
        let outcomes = match tasks.len() {
            0 => Vec::new(),
            1 => vec![tasks.remove(0).await],
            2 => {
                let right = tasks.pop().expect("second search task");
                let left = tasks.pop().expect("first search task");
                let (left, right) = join2(left, right).await;
                vec![left, right]
            }
            _ => unreachable!("the registry currently contains two providers"),
        };
        AggregateSearchResult {
            request_id,
            kind,
            outcomes,
        }
    }

    pub fn provider(&self, source: MusicSource) -> Result<Arc<dyn MusicProvider>, AppError> {
        self.registry.get(source)
    }

    pub fn provider_descriptors(&self) -> Vec<super::ProviderDescriptor> {
        self.registry.descriptors()
    }

    pub async fn lyrics(&self, id: SourceTrackId) -> Result<Lyrics, AppError> {
        let key = id.cache_key("lyrics-v5");
        if let Some(bytes) = self.cache_read(CacheNamespace::Lyrics, &key).await {
            if let Ok(lyrics) = serde_json::from_slice::<Lyrics>(&bytes) {
                return Ok(lyrics);
            }
        }
        let lyrics = self.provider(id.source)?.lyrics(id).await?;
        if let Ok(bytes) = serde_json::to_vec(&lyrics) {
            self.cache_write(CacheNamespace::Lyrics, &key, bytes).await;
        }
        Ok(lyrics)
    }

    pub async fn track_comments(
        &self,
        id: SourceTrackId,
        page: PageRequest,
    ) -> Result<TrackComments, AppError> {
        self.provider(id.source)?.comments(id, page).await
    }

    pub async fn track_mv(&self, track_id: SourceTrackId) -> Result<MvDetail, AppError> {
        self.provider(track_id.source)?.mv(track_id).await
    }

    pub async fn radio(
        &self,
        id: crate::domain::SourceId,
        page: PageRequest,
    ) -> Result<RadioDetail, AppError> {
        self.provider(id.source)?.radio(id, page).await
    }

    pub async fn recommendations(
        &self,
        source: MusicSource,
        page: PageRequest,
    ) -> Result<RecommendationFeed, AppError> {
        self.provider(source)?.recommendations(page).await
    }

    pub async fn cover(&self, source: MusicSource, url: String) -> Result<CoverImage, AppError> {
        let started = Instant::now();
        let mut status_code = None;
        let result = async {
            let bytes = self
                .cover_bytes_inner(source, &url, &mut status_code)
                .await?;
            encode_cover(&bytes).ok_or_else(|| unsupported_cover_error(source))
        }
        .await;
        self.log_cover(source, started, status_code, result.as_ref().err());
        result
    }

    pub async fn cover_bytes(&self, source: MusicSource, url: String) -> Result<Vec<u8>, AppError> {
        let started = Instant::now();
        let mut status_code = None;
        let result = self.cover_bytes_inner(source, &url, &mut status_code).await;
        self.log_cover(source, started, status_code, result.as_ref().err());
        result
    }

    async fn cover_bytes_inner(
        &self,
        source: MusicSource,
        value: &str,
        status_code: &mut Option<u16>,
    ) -> Result<Vec<u8>, AppError> {
        let url = cover_request_url(source, value)?;
        let key = format!("{:x}", Sha256::digest(format!("{source}:{url}").as_bytes()));
        if let Some(bytes) = self.cache_read(CacheNamespace::Cover, &key).await {
            if cover_mime(&bytes).is_some() {
                return Ok(bytes);
            }
        }

        let response = self
            .cover_client
            .get(url)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|error| {
                let kind = if error.is_timeout() {
                    AppErrorKind::Timeout
                } else {
                    AppErrorKind::Unavailable
                };
                AppError::new(kind, "cover_transport_error", "cover request failed")
                    .with_provider(source)
            })?;
        *status_code = Some(response.status().as_u16());
        if !response.status().is_success() {
            return Err(AppError::new(
                AppErrorKind::Unavailable,
                "cover_http_error",
                "cover provider returned an unsuccessful response",
            )
            .with_provider(source));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_COVER_BYTES as u64)
        {
            return Err(AppError::new(
                AppErrorKind::Protocol,
                "cover_response_too_large",
                "cover exceeds the response size limit",
            )
            .with_provider(source));
        }
        let bytes = response.bytes().await.map_err(|_| {
            AppError::new(
                AppErrorKind::Unavailable,
                "cover_response_error",
                "failed to read cover response",
            )
            .with_provider(source)
        })?;
        if bytes.len() > MAX_COVER_BYTES {
            return Err(AppError::new(
                AppErrorKind::Protocol,
                "cover_response_too_large",
                "cover exceeds the response size limit",
            )
            .with_provider(source));
        }
        if cover_mime(&bytes).is_none() {
            return Err(unsupported_cover_error(source));
        }
        self.cache_write(CacheNamespace::Cover, &key, bytes.to_vec())
            .await;
        Ok(bytes.to_vec())
    }

    fn log_cover(
        &self,
        source: MusicSource,
        started: Instant,
        status_code: Option<u16>,
        error: Option<&AppError>,
    ) {
        let Some(logger) = &self.logger else {
            return;
        };
        let level = if error.is_some() {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        let mut record = LogRecord::new(level, "catalog.cover", "cover request completed")
            .with_request(source.to_string(), "catalog/cover");
        record.method = Some("GET".to_string());
        record.status_code = status_code;
        record.latency_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        record.error_code = error.map(|error| error.code.clone());
        record.error_kind = error.map(|error| format!("{:?}", error.kind));
        let _ = logger.record(record);
    }

    async fn cache_read(&self, namespace: CacheNamespace, key: &str) -> Option<Vec<u8>> {
        let cache = self.cache.as_ref()?.clone();
        let key = key.to_string();
        match tauri::async_runtime::spawn_blocking(move || cache.get(namespace, &key)).await {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(_)) | Err(_) => {
                self.cache_failure("cache_read_failed");
                None
            }
        }
    }

    async fn cache_write(&self, namespace: CacheNamespace, key: &str, bytes: Vec<u8>) {
        let Some(cache) = self.cache.as_ref().cloned() else {
            return;
        };
        let key = key.to_string();
        if !matches!(
            tauri::async_runtime::spawn_blocking(move || cache.put(namespace, &key, &bytes)).await,
            Ok(Ok(()))
        ) {
            self.cache_failure("cache_write_failed");
        }
    }

    fn cache_failure(&self, code: &str) {
        if let Some(logger) = &self.logger {
            let mut record = LogRecord::new(
                LogLevel::Warn,
                "catalog.cache",
                "catalog cache operation failed; continuing without cache",
            );
            record.error_code = Some(code.to_string());
            let _ = logger.record(record);
        }
    }

    async fn search_provider(
        &self,
        provider: Arc<dyn MusicProvider>,
        request: SearchRequest,
        request_id: &str,
        cancellation: CancellationToken,
    ) -> ProviderSearchOutcome {
        let source = provider.source();
        let started = Instant::now();
        let deadline = started + self.policy.timeout;
        let mut attempts = 0;
        let result = if let Err(error) = request.validate() {
            Err(error.with_provider(source))
        } else if cancellation.is_cancelled() {
            Err(cancelled_error(source))
        } else {
            match self.circuit.admit(source, started) {
                Err(error) => Err(error),
                Ok(permit) => {
                    let result = loop {
                        attempts += 1;
                        let request = request.clone();
                        match run_cancellable(provider.search(request), deadline, &cancellation)
                            .await
                        {
                            Race::Ready(Ok(results)) => break Ok(results),
                            Race::Ready(Err(error)) => {
                                if attempts < self.policy.max_attempts && should_retry(&error) {
                                    self.log(request_id, source, started, attempts, Some(&error));
                                    let retry_at =
                                        (Instant::now() + self.policy.retry_delay).min(deadline);
                                    if !sleep_until(retry_at, &cancellation).await {
                                        break Err(cancelled_error(source));
                                    }
                                    if Instant::now() >= deadline {
                                        break Err(timeout_error(source));
                                    }
                                } else {
                                    break Err(error);
                                }
                            }
                            Race::TimedOut => break Err(timeout_error(source)),
                            Race::Cancelled => break Err(cancelled_error(source)),
                        }
                    };
                    match &result {
                        Ok(_) => self.circuit.success(source),
                        Err(error) if counts_toward_circuit(error) => {
                            self.circuit.failure(source, permit, Instant::now());
                        }
                        Err(_) if permit == CircuitPermit::HalfOpen => {
                            self.circuit.success(source);
                        }
                        Err(_) => {}
                    }
                    result
                }
            }
        };
        self.log(request_id, source, started, attempts, result.as_ref().err());
        let (results, error) = match result {
            Ok(results) => (Some(results), None),
            Err(error) => (None, Some(error)),
        };
        ProviderSearchOutcome {
            source,
            results,
            error,
            attempts,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    fn log(
        &self,
        request_id: &str,
        source: MusicSource,
        started: Instant,
        attempts: u32,
        error: Option<&AppError>,
    ) {
        let Some(logger) = &self.logger else {
            return;
        };
        let level = if error.is_some() {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        let mut record = LogRecord::new(level, "catalog.search", "provider search completed")
            .with_request(source.to_string(), "catalog/search");
        record.correlation_id = Some(request_id.to_string());
        record.latency_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        record.retry_count = Some(attempts.saturating_sub(1));
        record.error_code = error.map(|error| error.code.clone());
        record.error_kind = error.map(|error| format!("{:?}", error.kind));
        let _ = logger.record(record);
    }
}

fn cover_request_url(source: MusicSource, value: &str) -> Result<reqwest::Url, AppError> {
    let mut url = validate_cover_url(source, value)?;
    if source == MusicSource::Netease {
        // The documented thumbnail parameter avoids downloading multi-megabyte originals.
        url.set_query(Some(NETEASE_COVER_QUERY));
    }
    Ok(url)
}

fn validate_cover_url(source: MusicSource, value: &str) -> Result<reqwest::Url, AppError> {
    let invalid = || {
        AppError::invalid_input("cover URL is not allowed for this provider").with_provider(source)
    };
    if value.len() > 4096 {
        return Err(invalid());
    }
    let mut url = reqwest::Url::parse(value).map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(&invalid)?;
    let host_allowed = match source {
        MusicSource::Netease => host == "music.126.net" || host.ends_with(".music.126.net"),
        MusicSource::Qq => {
            host == "gtimg.cn"
                || host.ends_with(".gtimg.cn")
                || host == "qpic.cn"
                || host.ends_with(".qpic.cn")
        }
    };
    let standard_port = match url.scheme() {
        "https" => 443,
        "http" => 80,
        _ => return Err(invalid()),
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(standard_port)
        || !host_allowed
    {
        return Err(invalid());
    }
    if url.scheme() == "http" {
        url.set_scheme("https").map_err(|_| invalid())?;
        url.set_port(None).map_err(|_| invalid())?;
    }
    url.set_fragment(None);
    Ok(url)
}

fn encode_cover(bytes: &[u8]) -> Option<CoverImage> {
    let mime = cover_mime(bytes)?;
    Some(CoverImage {
        data_url: format!("data:{mime};base64,{}", BASE64.encode(bytes)),
    })
}

fn cover_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn unsupported_cover_error(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Protocol,
        "cover_unsupported_image",
        "cover is not a supported JPEG, PNG, or WebP image",
    )
    .with_provider(source)
}

pub fn next_request_id() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let sequence = REQUEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("search-{timestamp}-{sequence}")
}

fn should_retry(error: &AppError) -> bool {
    error.retryable
        && matches!(
            error.kind,
            AppErrorKind::Timeout | AppErrorKind::Unavailable
        )
}

fn counts_toward_circuit(error: &AppError) -> bool {
    error.retryable && error.kind != AppErrorKind::Cancelled
}

fn timeout_error(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Timeout,
        "provider_search_timeout",
        "provider search timed out",
    )
    .with_provider(source)
}

fn cancelled_error(source: MusicSource) -> AppError {
    let mut error = AppError::new(
        AppErrorKind::Cancelled,
        "search_cancelled",
        "search was cancelled",
    )
    .with_provider(source);
    error.retryable = false;
    error
}

fn circuit_error(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Unavailable,
        "provider_circuit_open",
        "provider search is temporarily paused after repeated failures",
    )
    .with_provider(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_urls_are_https_and_restricted_to_provider_image_hosts() {
        assert!(validate_cover_url(MusicSource::Netease, "https://p1.music.126.net/a.jpg").is_ok());
        assert!(validate_cover_url(
            MusicSource::Qq,
            "https://y.gtimg.cn/music/photo_new/a.jpg?max_age=2592000"
        )
        .is_ok());
        assert!(validate_cover_url(MusicSource::Qq, "https://q.qpic.cn/a.jpg#fragment").is_ok());
        let upgraded = validate_cover_url(MusicSource::Netease, "http://p1.music.126.net/a.jpg")
            .expect("upgrade an allowed image URL");
        assert_eq!(upgraded.scheme(), "https");
        for invalid in [
            "ftp://p1.music.126.net/a.jpg",
            "https://music.126.net.example.com/a.jpg",
            "https://user:pass@p1.music.126.net/a.jpg",
            "https://p1.music.126.net:8443/a.jpg",
        ] {
            assert!(validate_cover_url(MusicSource::Netease, invalid).is_err());
        }
        assert!(validate_cover_url(MusicSource::Qq, "https://p1.music.126.net/a.jpg").is_err());
    }

    #[test]
    fn netease_covers_request_a_bounded_thumbnail_instead_of_the_original() {
        let netease = cover_request_url(
            MusicSource::Netease,
            "https://p1.music.126.net/a.jpg?param=2000y2000",
        )
        .expect("Netease thumbnail URL");
        assert_eq!(netease.query(), Some(NETEASE_COVER_QUERY));

        let qq = cover_request_url(
            MusicSource::Qq,
            "https://y.gtimg.cn/music/photo_new/a.jpg?max_age=2592000",
        )
        .expect("QQ cover URL");
        assert_eq!(qq.query(), Some("max_age=2592000"));
    }

    #[test]
    fn cover_encoding_accepts_only_known_image_signatures() {
        let jpeg = encode_cover(&[0xff, 0xd8, 0xff, 0x00]).expect("JPEG cover");
        assert_eq!(jpeg.data_url, "data:image/jpeg;base64,/9j/AA==");
        assert!(encode_cover(b"\x89PNG\r\n\x1a\nrest").is_some());
        assert!(encode_cover(b"RIFF\x00\x00\x00\x00WEBPrest").is_some());
        assert!(encode_cover(b"not an image").is_none());
    }

    #[test]
    fn cached_cover_is_returned_without_a_network_request() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join(".agent/tmp")
            .join(format!("catalog-cover-cache-{}", std::process::id()));
        let cache = Arc::new(FileCache::open(&directory, 1024).expect("open cover cache"));
        let url = "https://p1.music.126.net/cover.jpg";
        let request_url = cover_request_url(MusicSource::Netease, url).expect("thumbnail URL");
        let key = format!(
            "{:x}",
            Sha256::digest(format!("netease:{request_url}").as_bytes())
        );
        cache
            .put(CacheNamespace::Cover, &key, &[0xff, 0xd8, 0xff, 0x00])
            .expect("seed cached cover");
        let mut service = CatalogService::from_registry(ProviderRegistry::default(), None);
        service.cache = Some(cache);
        let bytes = tauri::async_runtime::block_on(
            service.cover_bytes(MusicSource::Netease, url.to_string()),
        )
        .expect("read cached cover bytes");
        assert_eq!(bytes, [0xff, 0xd8, 0xff, 0x00]);
        let image =
            tauri::async_runtime::block_on(service.cover(MusicSource::Netease, url.to_string()))
                .expect("read cached cover");
        let expected_prefix = concat!("data:", "image/jpeg", ";base64,");
        assert!(image.data_url.starts_with(expected_prefix));
        drop(service);
        std::fs::remove_dir_all(directory).expect("remove synthetic cover cache");
    }

    use crate::{
        domain::model::Track,
        providers::{Page, ProviderCapabilities, ProviderCapability, ProviderFuture},
    };

    struct StubProvider {
        source: MusicSource,
        attempts: AtomicU64,
        lyrics_calls: AtomicU64,
        behavior: fn(u64) -> StubBehavior,
    }

    enum StubBehavior {
        Success,
        Failure(AppErrorKind),
        Pending,
    }

    impl StubProvider {
        fn new(source: MusicSource, behavior: fn(u64) -> StubBehavior) -> Self {
            Self {
                source,
                attempts: AtomicU64::new(0),
                lyrics_calls: AtomicU64::new(0),
                behavior,
            }
        }
    }

    impl MusicProvider for StubProvider {
        fn source(&self) -> MusicSource {
            self.source
        }

        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::from([ProviderCapability::SearchTracks])
        }

        fn search(&self, _request: SearchRequest) -> ProviderFuture<'_, SearchResults> {
            Box::pin(async move {
                let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
                match (self.behavior)(attempt) {
                    StubBehavior::Success => Ok(SearchResults::Tracks(Page::new(
                        Vec::<Track>::new(),
                        PageRequest::default(),
                        Some(0),
                    ))),
                    StubBehavior::Failure(kind) => {
                        Err(
                            AppError::new(kind, "stub_failure", "synthetic provider failure")
                                .with_provider(self.source),
                        )
                    }
                    StubBehavior::Pending => std::future::pending().await,
                }
            })
        }

        fn lyrics(&self, id: SourceTrackId) -> ProviderFuture<'_, Lyrics> {
            Box::pin(async move {
                self.lyrics_calls.fetch_add(1, Ordering::SeqCst);
                Ok(Lyrics {
                    track_id: id,
                    original: Vec::new(),
                    translation: Vec::new(),
                    romanization: Vec::new(),
                })
            })
        }
    }

    use crate::providers::PageRequest;

    fn service(
        left: StubProvider,
        right: StubProvider,
        policy: SearchPolicy,
    ) -> (CatalogService, Arc<StubProvider>, Arc<StubProvider>) {
        let left = Arc::new(left);
        let right = Arc::new(right);
        let mut registry = ProviderRegistry::default();
        registry.register_arc(left.clone()).expect("register left");
        registry
            .register_arc(right.clone())
            .expect("register right");
        (
            CatalogService::with_policy(registry, None, policy),
            left,
            right,
        )
    }

    fn request() -> SearchRequest {
        SearchRequest::new("private query", SearchKind::Track, PageRequest::default())
            .expect("valid request")
    }

    fn fast_policy() -> SearchPolicy {
        SearchPolicy {
            timeout: Duration::from_millis(50),
            retry_delay: Duration::ZERO,
            ..SearchPolicy::default()
        }
    }

    fn succeed(_: u64) -> StubBehavior {
        StubBehavior::Success
    }

    fn unavailable(_: u64) -> StubBehavior {
        StubBehavior::Failure(AppErrorKind::Unavailable)
    }

    fn unavailable_then_success(attempt: u64) -> StubBehavior {
        if attempt == 1 {
            StubBehavior::Failure(AppErrorKind::Unavailable)
        } else {
            StubBehavior::Success
        }
    }

    fn failures_then_pending_then_success(attempt: u64) -> StubBehavior {
        match attempt {
            1 | 2 => StubBehavior::Failure(AppErrorKind::Unavailable),
            3 => StubBehavior::Pending,
            _ => StubBehavior::Success,
        }
    }

    #[test]
    fn searches_both_sources_and_retries_only_transient_failures() {
        let (service, left, right) = service(
            StubProvider::new(MusicSource::Netease, unavailable_then_success),
            StubProvider::new(MusicSource::Qq, succeed),
            fast_policy(),
        );
        let result =
            tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        assert!(result.request_id.starts_with("search-"));
        assert_eq!(result.outcomes.len(), 2);
        assert!(result
            .outcomes
            .iter()
            .all(|outcome| outcome.results.is_some()));
        assert_eq!(left.attempts.load(Ordering::SeqCst), 2);
        assert_eq!(right.attempts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn timeout_and_cancellation_do_not_wait_for_provider_futures() {
        let (service, _, _) = service(
            StubProvider::new(MusicSource::Netease, |_| StubBehavior::Pending),
            StubProvider::new(MusicSource::Qq, succeed),
            fast_policy(),
        );
        let result =
            tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        assert_eq!(
            result.outcomes[0].error.as_ref().expect("timeout").kind,
            AppErrorKind::Timeout
        );
        assert!(result.outcomes[1].results.is_some());

        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let result = tauri::async_runtime::block_on(service.search(request(), cancellation));
        assert!(result
            .outcomes
            .iter()
            .all(|outcome| outcome.error.as_ref().is_some_and(|error| !error.retryable)));
    }

    #[test]
    fn opens_one_provider_circuit_and_allows_a_half_open_probe() {
        let policy = SearchPolicy {
            max_attempts: 1,
            failure_threshold: 2,
            circuit_cooldown: Duration::from_millis(10),
            ..fast_policy()
        };
        let (service, left, right) = service(
            StubProvider::new(MusicSource::Netease, unavailable),
            StubProvider::new(MusicSource::Qq, succeed),
            policy,
        );
        for _ in 0..2 {
            tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        }
        let rejected =
            tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        assert_eq!(
            rejected.outcomes[0]
                .error
                .as_ref()
                .expect("circuit error")
                .code,
            "provider_circuit_open"
        );
        assert_eq!(left.attempts.load(Ordering::SeqCst), 2);
        assert_eq!(right.attempts.load(Ordering::SeqCst), 3);
        std::thread::sleep(Duration::from_millis(15));
        tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        assert_eq!(left.attempts.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn non_retryable_protocol_errors_fail_once_without_opening_the_circuit() {
        let (service, left, _) = service(
            StubProvider::new(MusicSource::Netease, |_| {
                StubBehavior::Failure(AppErrorKind::Protocol)
            }),
            StubProvider::new(MusicSource::Qq, succeed),
            fast_policy(),
        );
        for _ in 0..4 {
            tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        }
        assert_eq!(left.attempts.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn lyrics_reads_from_the_persistent_cache_after_the_first_fetch() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join(".agent/tmp")
            .join(format!("catalog-lyrics-cache-{}", std::process::id()));
        let cache = Arc::new(FileCache::open(&directory, 1024).expect("open lyrics cache"));
        let (mut service, left, _) = service(
            StubProvider::new(MusicSource::Netease, succeed),
            StubProvider::new(MusicSource::Qq, succeed),
            fast_policy(),
        );
        service.cache = Some(cache);
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        tauri::async_runtime::block_on(service.lyrics(id.clone())).expect("fetch lyrics");
        tauri::async_runtime::block_on(service.lyrics(id)).expect("read cached lyrics");
        assert_eq!(left.lyrics_calls.load(Ordering::SeqCst), 1);
        drop(service);
        std::fs::remove_dir_all(directory).expect("remove synthetic lyrics cache");
    }

    #[test]
    fn cancelled_half_open_probe_does_not_leave_the_circuit_stuck() {
        let policy = SearchPolicy {
            max_attempts: 1,
            failure_threshold: 2,
            circuit_cooldown: Duration::from_millis(10),
            ..fast_policy()
        };
        let (service, left, _) = service(
            StubProvider::new(MusicSource::Netease, failures_then_pending_then_success),
            StubProvider::new(MusicSource::Qq, succeed),
            policy,
        );
        for _ in 0..2 {
            tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        }
        std::thread::sleep(Duration::from_millis(15));
        let cancellation = CancellationToken::default();
        let worker_cancellation = cancellation.clone();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            worker_cancellation.cancel();
        });
        tauri::async_runtime::block_on(service.search(request(), cancellation));
        worker.join().expect("cancellation worker");
        tauri::async_runtime::block_on(service.search(request(), CancellationToken::default()));
        assert_eq!(left.attempts.load(Ordering::SeqCst), 4);
    }
}
