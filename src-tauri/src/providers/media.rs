use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::{
    diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger},
    domain::{
        model::{AudioQuality, QualityLevel},
        AppError, AppErrorKind, MusicSource, SourceTrackId,
    },
};

use super::{ProviderCapability, ProviderRegistry};

const MAX_CACHE_ENTRIES: usize = 64;
const MAX_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const QUALITY_UNAVAILABLE: &str = "media_quality_unavailable";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaResolutionRequest {
    pub id: SourceTrackId,
    pub quality: QualityLevel,
}

#[derive(Clone, PartialEq, Eq)]
pub struct MediaUrl {
    url: reqwest::Url,
}

impl MediaUrl {
    #[cfg(test)]
    pub(crate) fn parse_unchecked(value: &str) -> Self {
        Self {
            url: reqwest::Url::parse(value).expect("valid test media URL"),
        }
    }

    pub fn parse(source: MusicSource, value: &str) -> Result<Self, AppError> {
        Ok(Self {
            url: validate_media_url(source, value)?,
        })
    }

    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }
}

impl fmt::Debug for MediaUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MediaUrl(<redacted>)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaQualityAttempt {
    pub quality: QualityLevel,
    pub error_code: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedMedia {
    pub track_id: SourceTrackId,
    pub url: MediaUrl,
    pub quality: AudioQuality,
    pub requested_quality: QualityLevel,
    pub attempted_qualities: Vec<MediaQualityAttempt>,
    pub expires_at_ms: u64,
    pub size_bytes: Option<u64>,
}

impl fmt::Debug for ResolvedMedia {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResolvedMedia")
            .field("track_id", &self.track_id)
            .field("url", &self.url)
            .field("quality", &self.quality)
            .field("requested_quality", &self.requested_quality)
            .field("attempted_qualities", &self.attempted_qualities)
            .field("expires_at_ms", &self.expires_at_ms)
            .field("size_bytes", &self.size_bytes)
            .finish()
    }
}

#[derive(Debug, Clone, Copy)]
struct MediaCachePolicy {
    max_entries: usize,
    max_ttl: Duration,
}

impl Default for MediaCachePolicy {
    fn default() -> Self {
        Self {
            max_entries: MAX_CACHE_ENTRIES,
            max_ttl: MAX_CACHE_TTL,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct MediaCacheKey {
    id: SourceTrackId,
    requested_quality: QualityLevel,
}

#[derive(Debug)]
struct CacheEntry {
    media: ResolvedMedia,
    last_access: Instant,
}

pub struct MediaResolutionService {
    registry: ProviderRegistry,
    cache: Mutex<HashMap<MediaCacheKey, CacheEntry>>,
    policy: MediaCachePolicy,
    logger: Option<Arc<RuntimeLogger>>,
}

impl MediaResolutionService {
    pub fn new(
        logger: Option<Arc<RuntimeLogger>>,
        qq_session: Option<crate::security::session::AccountSession>,
        netease_session_store: Option<crate::security::session::AccountSessionStore>,
    ) -> Result<Self, AppError> {
        let mut registry = ProviderRegistry::default();
        let netease = match netease_session_store {
            Some(store) => super::netease::NeteaseClient::with_session_store(store)?,
            None => super::netease::NeteaseClient::new()?,
        };
        registry.register(netease)?;
        registry.register(super::qq::QqClient::with_session(qq_session)?)?;
        Ok(Self::with_registry(registry, logger))
    }

    fn with_registry(registry: ProviderRegistry, logger: Option<Arc<RuntimeLogger>>) -> Self {
        Self {
            registry,
            cache: Mutex::new(HashMap::new()),
            policy: MediaCachePolicy::default(),
            logger,
        }
    }

    pub async fn resolve(
        &self,
        id: SourceTrackId,
        quality: QualityLevel,
    ) -> Result<ResolvedMedia, AppError> {
        if !matches!(
            quality,
            QualityLevel::Standard | QualityLevel::High | QualityLevel::Lossless
        ) {
            return Err(AppError::invalid_input(
                "media quality must be standard, high, or lossless",
            ));
        }
        let provider = self.registry.get(id.source)?;
        if !provider
            .capabilities()
            .supports(ProviderCapability::MediaResolution)
        {
            return Err(unsupported_media(id.source));
        }

        let key = MediaCacheKey {
            id: id.clone(),
            requested_quality: quality,
        };
        let started = Instant::now();
        if let Some(media) = self.cache_get(&key) {
            self.log_resolution(
                id.source,
                quality,
                media.quality.level,
                true,
                0,
                started,
                None,
            );
            return Ok(media);
        }

        let mut attempts: Vec<MediaQualityAttempt> = Vec::new();
        let mut unavailable: Option<AppError> = None;
        for attempt_quality in quality_fallback_order(quality) {
            let request = MediaResolutionRequest {
                id: id.clone(),
                quality: attempt_quality,
            };
            match provider.resolve_media(request).await {
                Ok(mut media) => {
                    let attempt_count = u32::try_from(attempts.len() + 1).unwrap_or(u32::MAX);
                    media.requested_quality = quality;
                    media.attempted_qualities = attempts;
                    self.cache_put(&key, &mut media);
                    self.log_resolution(
                        id.source,
                        quality,
                        media.quality.level,
                        false,
                        attempt_count,
                        started,
                        None,
                    );
                    return Ok(media);
                }
                Err(error) if error.code == QUALITY_UNAVAILABLE => {
                    attempts.push(MediaQualityAttempt {
                        quality: attempt_quality,
                        error_code: Some(error.code.clone()),
                    });
                    unavailable = Some(error);
                }
                Err(error) => {
                    self.log_resolution(
                        id.source,
                        quality,
                        attempt_quality,
                        false,
                        u32::try_from(attempts.len() + 1).unwrap_or(u32::MAX),
                        started,
                        Some(&error),
                    );
                    return Err(error);
                }
            }
        }
        let error = unavailable.unwrap_or_else(|| unsupported_media(id.source));
        self.log_resolution(
            id.source,
            quality,
            quality,
            false,
            u32::try_from(attempts.len()).unwrap_or(u32::MAX),
            started,
            Some(&error),
        );
        Err(error)
    }

    fn cache_get(&self, key: &MediaCacheKey) -> Option<ResolvedMedia> {
        let mut cache = self.lock_cache();
        let now = now_ms();
        let entry = cache.get_mut(key)?;
        if entry.media.expires_at_ms <= now {
            cache.remove(key);
            return None;
        }
        entry.last_access = Instant::now();
        Some(entry.media.clone())
    }

    fn cache_put(&self, key: &MediaCacheKey, media: &mut ResolvedMedia) {
        let now = now_ms();
        let max_expires = now.saturating_add(self.policy.max_ttl.as_millis() as u64);
        if media.expires_at_ms > max_expires {
            media.expires_at_ms = max_expires;
        }
        let mut cache = self.lock_cache();
        cache.retain(|_, entry| entry.media.expires_at_ms > now);
        while cache.len() >= self.policy.max_entries {
            let evicted = cache
                .iter()
                .min_by_key(|(_, entry)| entry.last_access)
                .map(|(key, _)| key.clone());
            let Some(evicted) = evicted else {
                break;
            };
            cache.remove(&evicted);
        }
        cache.insert(
            key.clone(),
            CacheEntry {
                media: media.clone(),
                last_access: Instant::now(),
            },
        );
    }

    fn lock_cache(&self) -> std::sync::MutexGuard<'_, HashMap<MediaCacheKey, CacheEntry>> {
        self.cache.lock().unwrap_or_else(|error| error.into_inner())
    }

    #[allow(clippy::too_many_arguments)]
    fn log_resolution(
        &self,
        source: MusicSource,
        requested: QualityLevel,
        selected: QualityLevel,
        cache_hit: bool,
        attempts: u32,
        started: Instant,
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
        let message = if cache_hit {
            "media URL cache hit".to_string()
        } else {
            format!("media resolution completed: {requested:?} -> {selected:?}")
        };
        let mut record = LogRecord::new(level, "media.resolution", message)
            .with_request(source.to_string(), "media/resolve");
        record.provider = Some(source.to_string());
        record.endpoint = Some("resolve-media".to_string());
        record.method = Some("POST".to_string());
        record.error_code = error.map(|error| error.code.clone());
        record.error_kind = error.map(|error| format!("{:?}", error.kind));
        record.retry_count = Some(attempts.saturating_sub(1));
        record.latency_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        let _ = logger.record(record);
    }
}

pub(crate) fn quality_unavailable(source: MusicSource) -> AppError {
    let mut error = AppError::new(
        AppErrorKind::Forbidden,
        QUALITY_UNAVAILABLE,
        "requested media quality is unavailable",
    )
    .with_provider(source);
    error.retryable = false;
    error
}

pub(crate) fn media_protocol_error(
    source: MusicSource,
    code: impl Into<String>,
    message: impl Into<String>,
) -> AppError {
    AppError::new(AppErrorKind::Protocol, code, message).with_provider(source)
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn media_expiry_ms(lifetime: u64) -> Result<u64, AppError> {
    let now = now_ms();
    let expires = now
        .checked_add(lifetime.saturating_mul(1_000))
        .ok_or_else(media_protocol_error_expiry)?;
    if expires <= now {
        return Err(media_protocol_error_expiry());
    }
    Ok(expires)
}

fn media_protocol_error_expiry() -> AppError {
    AppError::new(
        AppErrorKind::Protocol,
        "media_expiry_invalid",
        "provider returned an invalid media expiry",
    )
}

fn unsupported_media(source: MusicSource) -> AppError {
    let mut error = AppError::new(
        AppErrorKind::Unavailable,
        "provider_media_unsupported",
        "provider does not support media resolution",
    )
    .with_provider(source);
    error.retryable = false;
    error
}

fn quality_fallback_order(requested: QualityLevel) -> Vec<QualityLevel> {
    match requested {
        QualityLevel::Lossless => vec![
            QualityLevel::Lossless,
            QualityLevel::High,
            QualityLevel::Standard,
        ],
        QualityLevel::High => vec![QualityLevel::High, QualityLevel::Standard],
        QualityLevel::Standard => vec![QualityLevel::Standard],
        _ => vec![QualityLevel::Standard],
    }
}

fn validate_media_url(source: MusicSource, value: &str) -> Result<reqwest::Url, AppError> {
    let invalid = || media_protocol_url_error(source);
    if value.len() > 8192 {
        return Err(invalid());
    }
    let url = reqwest::Url::parse(value).map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(&invalid)?;
    let host_allowed = match source {
        MusicSource::Netease => host == "music.126.net" || host.ends_with(".music.126.net"),
        MusicSource::Qq => host == "qq.com" || host.ends_with(".qq.com"),
    };
    let standard_port = match url.scheme() {
        "http" => 80,
        "https" => 443,
        _ => return Err(invalid()),
    };
    if !host_allowed
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(standard_port)
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    Ok(url)
}

fn media_protocol_url_error(source: MusicSource) -> AppError {
    media_protocol_error(
        source,
        "media_url_not_allowed",
        "provider returned a media URL outside its allowlist",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{
        MediaResolutionRequest, MusicProvider, ProviderCapabilities, ProviderFuture, ResolvedMedia,
    };
    use std::sync::atomic::{AtomicU64, Ordering};

    struct StubMediaProvider {
        source: MusicSource,
        calls: AtomicU64,
        behavior: fn(u64, QualityLevel) -> StubOutcome,
    }

    enum StubOutcome {
        Success(QualityLevel),
        QualityUnavailable,
        Failure(AppErrorKind),
    }

    impl StubMediaProvider {
        fn new(source: MusicSource, behavior: fn(u64, QualityLevel) -> StubOutcome) -> Self {
            Self {
                source,
                calls: AtomicU64::new(0),
                behavior,
            }
        }
    }

    impl MusicProvider for StubMediaProvider {
        fn source(&self) -> MusicSource {
            self.source
        }

        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::from([ProviderCapability::MediaResolution])
        }

        fn resolve_media(
            &self,
            request: MediaResolutionRequest,
        ) -> ProviderFuture<'_, ResolvedMedia> {
            Box::pin(async move {
                let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
                match (self.behavior)(call, request.quality) {
                    StubOutcome::Success(level) => Ok(resolved(&request, level)),
                    StubOutcome::QualityUnavailable => Err(quality_unavailable(self.source)),
                    StubOutcome::Failure(kind) => {
                        Err(
                            AppError::new(kind, "stub_media_failure", "synthetic media failure")
                                .with_provider(self.source),
                        )
                    }
                }
            })
        }
    }

    fn resolved(request: &MediaResolutionRequest, level: QualityLevel) -> ResolvedMedia {
        ResolvedMedia {
            track_id: request.id.clone(),
            url: MediaUrl::parse(
                request.id.source,
                "https://p1.music.126.net/media.flac?sign=synthetic",
            )
            .expect("valid URL"),
            quality: AudioQuality {
                level,
                format: Some("flac".to_string()),
                bitrate_kbps: None,
                sample_rate_hz: None,
                channels: None,
            },
            requested_quality: request.quality,
            attempted_qualities: Vec::new(),
            expires_at_ms: now_ms() + 60_000,
            size_bytes: Some(1_000),
        }
    }

    fn service(provider: StubMediaProvider) -> (MediaResolutionService, Arc<StubMediaProvider>) {
        let provider = Arc::new(provider);
        let mut registry = ProviderRegistry::default();
        registry.register_arc(provider.clone()).expect("register");
        (
            MediaResolutionService::with_registry(registry, None),
            provider,
        )
    }

    #[test]
    fn media_urls_are_redacted_and_domain_checked() {
        let url = MediaUrl::parse(
            MusicSource::Netease,
            "https://p1.music.126.net/media.flac?sign=synthetic",
        )
        .expect("valid Netease URL");
        assert_eq!(format!("{url:?}"), "MediaUrl(<redacted>)");
        assert!(MediaUrl::parse(MusicSource::Qq, "https://example.com/a.flac").is_err());
        assert!(
            MediaUrl::parse(MusicSource::Qq, "https://user@stream.qqmusic.qq.com/a.flac").is_err()
        );
    }

    #[test]
    fn falls_back_and_reports_every_attempt() {
        fn behavior(call: u64, quality: QualityLevel) -> StubOutcome {
            if call == 1 && quality == QualityLevel::Lossless {
                StubOutcome::QualityUnavailable
            } else {
                StubOutcome::Success(QualityLevel::High)
            }
        }
        let (service, provider) = service(StubMediaProvider::new(MusicSource::Netease, behavior));
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let media = tauri::async_runtime::block_on(service.resolve(id, QualityLevel::Lossless))
            .expect("resolve with fallback");
        assert_eq!(media.requested_quality, QualityLevel::Lossless);
        assert_eq!(media.quality.level, QualityLevel::High);
        assert_eq!(media.attempted_qualities.len(), 1);
        assert_eq!(media.attempted_qualities[0].quality, QualityLevel::Lossless);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn non_fallback_errors_stop_immediately() {
        fn behavior(_: u64, _: QualityLevel) -> StubOutcome {
            StubOutcome::Failure(AppErrorKind::Forbidden)
        }
        let (service, provider) = service(StubMediaProvider::new(MusicSource::Qq, behavior));
        let id = SourceTrackId::new(MusicSource::Qq, "track_mid").expect("track ID");
        let error = tauri::async_runtime::block_on(service.resolve(id, QualityLevel::Lossless))
            .expect_err("failure must stop fallback");
        assert_eq!(error.code, "stub_media_failure");
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn cache_hits_do_not_call_the_provider_and_expires() {
        fn behavior(_: u64, quality: QualityLevel) -> StubOutcome {
            StubOutcome::Success(quality)
        }
        let (service, provider) = service(StubMediaProvider::new(MusicSource::Netease, behavior));
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let first = tauri::async_runtime::block_on(service.resolve(id.clone(), QualityLevel::High))
            .expect("first resolution");
        let second = tauri::async_runtime::block_on(service.resolve(id, QualityLevel::High))
            .expect("cache hit");
        assert_eq!(first.url, second.url);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);

        let key = MediaCacheKey {
            id: second.track_id.clone(),
            requested_quality: QualityLevel::High,
        };
        {
            let mut cache = service.lock_cache();
            let entry = cache.get_mut(&key).expect("cache entry");
            entry.media.expires_at_ms = now_ms();
        }
        let id = second.track_id.clone();
        let result = tauri::async_runtime::block_on(service.resolve(id, QualityLevel::High));
        assert!(result.is_ok());
        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
    }
}
