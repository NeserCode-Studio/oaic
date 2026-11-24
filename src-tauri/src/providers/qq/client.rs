use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{RequestBuilder, StatusCode};
use serde_json::{json, Value};
use tracing::instrument;

use crate::{
    domain::{
        model::{Lyrics, QualityLevel, Track},
        AppError, AppErrorKind, MusicSource, SourceId, SourceTrackId,
    },
    providers::{
        media::{MediaResolutionRequest, ResolvedMedia},
        AlbumDetail, ArtistDetail, MusicProvider, PageRequest, PlaylistDetail,
        ProviderCapabilities, ProviderCapability, ProviderFuture, SearchKind, SearchRequest,
        SearchResults,
    },
    security::session::AccountSession,
};

use super::mapper;

const C_BASE_URL: &str = "https://c.y.qq.com";
const U_BASE_URL: &str = "https://u.y.qq.com";
const C_REFERER: &str = "https://c.y.qq.com/";
const U_REFERER: &str = "https://y.qq.com/portal/player.html";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

pub struct QqClient {
    client: reqwest::Client,
    c_base_url: String,
    u_base_url: String,
    session: Option<AccountSession>,
}

impl QqClient {
    pub fn new() -> Result<Self, AppError> {
        Self::with_session(None)
    }

    pub fn with_session(session: Option<AccountSession>) -> Result<Self, AppError> {
        Self::with_base_urls(
            C_BASE_URL.to_string(),
            U_BASE_URL.to_string(),
            REQUEST_TIMEOUT,
            session,
        )
    }

    fn with_base_urls(
        c_base_url: String,
        u_base_url: String,
        request_timeout: Duration,
        session: Option<AccountSession>,
    ) -> Result<Self, AppError> {
        let client = reqwest::Client::builder()
            .cookie_store(false)
            .timeout(request_timeout)
            .build()
            .map_err(|_| transport_error(AppErrorKind::Internal, "qq_client_init"))?;
        Ok(Self {
            client,
            c_base_url,
            u_base_url,
            session,
        })
    }

    async fn get_c(&self, path: &str, query: Value) -> Result<Value, AppError> {
        let request = self
            .client
            .get(format!("{}{path}", self.c_base_url))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, C_REFERER)
            .query(&query);
        send(request).await
    }

    async fn get_u(&self, query: Value) -> Result<Value, AppError> {
        let request = self
            .client
            .get(format!("{}/cgi-bin/musicu.fcg", self.u_base_url))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, U_REFERER)
            .query(&query);
        send(request).await
    }

    #[instrument(skip(self, request_body))]
    async fn get_u_signed(&self, request_body: Value) -> Result<Value, AppError> {
        let payload = serde_json::to_string(&request_body)
            .map_err(|_| transport_error(AppErrorKind::Internal, "qq_request_serialization"))?;
        let sign = super::sign::zzc_sign(&payload);
        let query = json!({
            "data": payload,
            "format": "json",
            "sign": sign,
            "_": now_ms()
        });
        let request = self
            .client
            .get(format!("{}/cgi-bin/musicu.fcg", self.u_base_url))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, U_REFERER)
            .query(&query);
        let request = if let Some(session) = &self.session {
            let expires_at_ms = session.expires_at_ms().unwrap_or(u64::MAX);
            if expires_at_ms <= now_ms() {
                let mut error = transport_error(AppErrorKind::SessionExpired, "qq_session_expired");
                error.retryable = false;
                return Err(error);
            }
            let cookie = session
                .field("set_cookie")
                .unwrap_or_default()
                .replace('\n', "; ");
            request.header(reqwest::header::COOKIE, cookie)
        } else {
            request
        };
        send(request).await
    }
}

impl MusicProvider for QqClient {
    fn source(&self) -> MusicSource {
        MusicSource::Qq
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::from([
            ProviderCapability::SearchTracks,
            ProviderCapability::TrackDetail,
            ProviderCapability::ArtistDetail,
            ProviderCapability::AlbumDetail,
            ProviderCapability::PlaylistDetail,
            ProviderCapability::Lyrics,
            ProviderCapability::MediaResolution,
        ])
    }

    fn search(&self, request: SearchRequest) -> ProviderFuture<'_, SearchResults> {
        Box::pin(async move {
            request.validate()?;
            let kind = request.kind;
            let page = request.page;
            let category = match kind {
                SearchKind::Track => 1,
                SearchKind::Artist | SearchKind::Album | SearchKind::Playlist => {
                    let mut error = AppError::new(
                        AppErrorKind::Unavailable,
                        "provider_capability_unsupported",
                        "QQ Music category search is not supported by the verified protocol",
                    )
                    .with_provider(MusicSource::Qq);
                    error.retryable = false;
                    return Err(error);
                }
            };
            let body = self
                .get_c(
                    "/soso/fcgi-bin/client_search_cp",
                    json!({
                        "w": request.query,
                        "n": page.limit,
                        "p": page.page,
                        "catZhida": category,
                        "format": "json",
                        "outCharset": "utf-8",
                        "ct": 24,
                        "qqmusic_ver": 1298,
                        "remoteplace": "txt.yqq.song",
                        "t": 0,
                        "aggr": 1,
                        "cr": 1,
                        "lossless": 0,
                        "flag_qc": 0,
                        "platform": "yqq.json"
                    }),
                )
                .await?;
            mapper::map_search(&body, kind, page)
        })
    }

    fn track(&self, id: SourceTrackId) -> ProviderFuture<'_, Track> {
        Box::pin(async move {
            validate_track_source(&id)?;
            let data = song_detail_data(&id.native_id);
            let body = self
                .get_u(json!({
                    "format": "json",
                    "inCharset": "utf8",
                    "outCharset": "utf-8",
                    "notice": 0,
                    "platform": "yqq.json",
                    "needNewCode": 0,
                    "data": encode_data(&data)?
                }))
                .await?;
            ensure_module(&body, "songinfo")?;
            mapper::map_track_detail(&body)
        })
    }

    fn artist(&self, id: SourceId, page: PageRequest) -> ProviderFuture<'_, ArtistDetail> {
        Box::pin(async move {
            page.validate()?;
            let id = validate_source(&id)?;
            let data = json!({
                "comm": { "ct": 24, "cv": 0 },
                "singer": {
                    "method": "get_singer_detail_info",
                    "module": "music.web_singer_info_svr",
                    "param": {
                        "sort": 5,
                        "singermid": id,
                        "sin": page.offset(),
                        "num": page.limit
                    }
                }
            });
            let body = self
                .get_u(json!({
                    "format": "json",
                    "singermid": id,
                    "data": encode_data(&data)?
                }))
                .await?;
            ensure_module(&body, "singer")?;
            mapper::map_artist_detail(&body, page)
        })
    }

    fn album(&self, id: SourceId, page: PageRequest) -> ProviderFuture<'_, AlbumDetail> {
        Box::pin(async move {
            page.validate()?;
            let id = validate_source(&id)?;
            let body = self
                .get_c(
                    "/v8/fcg-bin/fcg_v8_album_info_cp.fcg",
                    json!({
                        "albummid": id,
                        "format": "json",
                        "outCharset": "utf-8"
                    }),
                )
                .await?;
            mapper::map_album_detail(&body, page)
        })
    }

    fn playlist(&self, id: SourceId, page: PageRequest) -> ProviderFuture<'_, PlaylistDetail> {
        Box::pin(async move {
            page.validate()?;
            let id = validate_source(&id)?;
            if !id.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(AppError::invalid_input("QQ playlist ID must be numeric")
                    .with_provider(MusicSource::Qq));
            }
            let body = self
                .get_c(
                    "/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg",
                    json!({
                        "disstid": id,
                        "format": "json",
                        "outCharset": "utf-8",
                        "type": 1,
                        "json": 1,
                        "utf8": 1,
                        "onlysong": 0,
                        "new_format": 1
                    }),
                )
                .await?;
            mapper::map_playlist_detail(&body, page)
        })
    }

    fn lyrics(&self, id: SourceTrackId) -> ProviderFuture<'_, Lyrics> {
        Box::pin(async move {
            validate_track_source(&id)?;
            if id.native_id.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(
                    AppError::invalid_input("QQ lyric lookup requires a songmid")
                        .with_provider(MusicSource::Qq),
                );
            }
            let body = self
                .get_c(
                    "/lyric/fcgi-bin/fcg_query_lyric_new.fcg",
                    json!({
                        "songmid": id.native_id,
                        "format": "json",
                        "outCharset": "utf-8",
                        "pcachetime": now_ms().to_string()
                    }),
                )
                .await?;
            mapper::map_lyrics(&body, id)
        })
    }

    fn resolve_media(&self, request: MediaResolutionRequest) -> ProviderFuture<'_, ResolvedMedia> {
        Box::pin(async move {
            validate_track_source(&request.id)?;
            let quality = qq_quality(request.quality);
            let songmid = request.id.native_id.clone();
            let filename = format!("{}{songmid}{songmid}{}", quality.prefix, quality.extension);
            let uin = self
                .session
                .as_ref()
                .and_then(|session| session.field("musicid"))
                .unwrap_or("0");
            let request_body = json!({
                "req_0": {
                    "module": "vkey.GetVkeyServer",
                    "method": "CgiGetVkey",
                    "param": {
                        "filename": [filename],
                        "guid": "1429839143",
                        "songmid": [songmid],
                        "songtype": [0],
                        "uin": uin,
                        "loginflag": 1,
                        "platform": "20"
                    }
                },
                "loginUin": uin,
                "comm": {
                    "uin": uin,
                    "format": "json",
                    "ct": 24,
                    "cv": 0
                }
            });
            let body = self.get_u_signed(request_body).await?;
            mapper::map_media_resolution(&body, request.id, request.quality)
        })
    }
}

struct QqQuality {
    prefix: &'static str,
    extension: &'static str,
}

fn qq_quality(quality: QualityLevel) -> QqQuality {
    match quality {
        QualityLevel::Lossless => QqQuality {
            prefix: "F000",
            extension: ".flac",
        },
        QualityLevel::High => QqQuality {
            prefix: "M800",
            extension: ".mp3",
        },
        _ => QqQuality {
            prefix: "M500",
            extension: ".mp3",
        },
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn song_detail_data(id: &str) -> Value {
    let numeric = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
    json!({
        "comm": { "ct": 24, "cv": 0 },
        "songinfo": {
            "method": "get_song_detail_yqq",
            "module": "music.pf_song_detail_svr",
            "param": {
                "song_type": 0,
                "song_mid": if numeric { "" } else { id },
                "song_id": if numeric { id } else { "" }
            }
        }
    })
}

fn encode_data(data: &Value) -> Result<String, AppError> {
    serde_json::to_string(data)
        .map_err(|_| transport_error(AppErrorKind::Internal, "qq_request_serialization"))
}

fn validate_source(id: &SourceId) -> Result<&str, AppError> {
    if id.source != MusicSource::Qq {
        return Err(
            AppError::invalid_input("source must be QQ Music").with_provider(MusicSource::Qq)
        );
    }
    Ok(&id.native_id)
}

fn validate_track_source(id: &SourceTrackId) -> Result<(), AppError> {
    if id.source != MusicSource::Qq {
        return Err(
            AppError::invalid_input("track source must be QQ Music").with_provider(MusicSource::Qq)
        );
    }
    Ok(())
}

fn ensure_module(body: &Value, module: &str) -> Result<(), AppError> {
    let code = body
        .get(module)
        .and_then(|value| value.get("code"))
        .and_then(Value::as_i64)
        .ok_or_else(|| transport_error(AppErrorKind::Protocol, "qq_module_missing"))?;
    if code == 0 {
        Ok(())
    } else {
        Err(business_error(code))
    }
}

async fn send(request: RequestBuilder) -> Result<Value, AppError> {
    let response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            transport_error(AppErrorKind::Timeout, "qq_timeout")
        } else {
            transport_error(AppErrorKind::Unavailable, "qq_transport_error")
        }
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(http_error(status));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(transport_error(
            AppErrorKind::Protocol,
            "qq_response_too_large",
        ));
    }
    let bytes = response.bytes().await.map_err(|error| {
        if error.is_timeout() {
            transport_error(AppErrorKind::Timeout, "qq_timeout")
        } else {
            transport_error(AppErrorKind::Unavailable, "qq_response_error")
        }
    })?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(transport_error(
            AppErrorKind::Protocol,
            "qq_response_too_large",
        ));
    }
    let body: Value = serde_json::from_slice(&bytes)
        .map_err(|_| transport_error(AppErrorKind::Protocol, "qq_invalid_json"))?;
    let code = body
        .get("code")
        .and_then(Value::as_i64)
        .ok_or_else(|| transport_error(AppErrorKind::Protocol, "qq_code_missing"))?;
    if code != 0 {
        return Err(business_error(code));
    }
    Ok(body)
}

fn http_error(status: StatusCode) -> AppError {
    let kind = match status {
        StatusCode::UNAUTHORIZED => AppErrorKind::Unauthorized,
        StatusCode::FORBIDDEN => AppErrorKind::Forbidden,
        StatusCode::NOT_FOUND => AppErrorKind::NotFound,
        StatusCode::TOO_MANY_REQUESTS => AppErrorKind::RateLimited,
        status if status.is_server_error() => AppErrorKind::Unavailable,
        _ => AppErrorKind::Protocol,
    };
    transport_error(kind, format!("qq_http_{}", status.as_u16()))
}

fn business_error(code: i64) -> AppError {
    let kind = match code {
        401 => AppErrorKind::Unauthorized,
        403 => AppErrorKind::Forbidden,
        404 => AppErrorKind::NotFound,
        429 => AppErrorKind::RateLimited,
        500..=599 => AppErrorKind::Unavailable,
        _ => AppErrorKind::Protocol,
    };
    transport_error(kind, format!("qq_business_{code}"))
}

fn transport_error(kind: AppErrorKind, code: impl Into<String>) -> AppError {
    AppError::new(kind, code, "QQ Music request failed").with_provider(MusicSource::Qq)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{
        media::MediaResolutionRequest,
        test_support::{MockResponse, MockServer},
    };
    use std::collections::BTreeMap;

    fn test_client(server: &MockServer, timeout: Duration) -> QqClient {
        QqClient::with_base_urls(server.url(), server.url(), timeout, None).expect("test QQ client")
    }

    #[test]
    fn mock_search_sends_the_query_and_maps_track_identity() {
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 0,
                "data": {
                    "song": {
                        "totalnum": 4,
                        "list": [{
                            "songid": 123,
                            "songmid": "track_mid",
                            "songname": "Mock track",
                            "singer": [{ "id": 10, "mid": "artist_mid", "name": "Artist" }],
                            "albummid": "album_mid",
                            "albumname": "Album",
                            "interval": 123,
                            "size128": 1000,
                            "pay": { "payplay": 0 }
                        }]
                    }
                }
            }),
        ));
        let client = test_client(&server, Duration::from_secs(1));
        let page = PageRequest::new(2, 2).expect("page request");
        let result = tauri::async_runtime::block_on(
            client
                .search(SearchRequest::new("mock query", SearchKind::Track, page).expect("search")),
        )
        .expect("mock search");
        let SearchResults::Tracks(result) = result else {
            panic!("expected tracks");
        };
        assert_eq!(result.page, 2);
        assert!(result.has_more);
        assert_eq!(result.items[0].id.native_id, "track_mid");
        assert_eq!(result.items[0].duration_ms, 123_000);
        assert!(result.items[0]
            .album
            .as_ref()
            .and_then(|album| album.cover_url.as_deref())
            .is_some_and(|url| url.contains("album_mid")));

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        let (path, query) = requests[0].target.split_once('?').expect("query string");
        assert_eq!(path, "/soso/fcgi-bin/client_search_cp");
        let query: BTreeMap<String, String> =
            serde_urlencoded::from_str(query).expect("query parameters");
        assert_eq!(query.get("w").map(String::as_str), Some("mock query"));
        assert_eq!(query.get("p").map(String::as_str), Some("2"));
        assert_eq!(query.get("n").map(String::as_str), Some("2"));
        assert_eq!(query.get("catZhida").map(String::as_str), Some("1"));
    }

    #[test]
    fn mock_media_resolution_builds_a_signed_vkey_request() {
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 0,
                "req_0": {
                    "code": 0,
                    "data": {
                        "expiration": 120,
                        "sip": ["http://dl.stream.qqmusic.qq.com/"],
                        "midurlinfo": [{
                            "result": 0,
                            "subcode": 0,
                            "songmid": "track_mid",
                            "filename": "F000track_midtrack_mid.flac",
                            "purl": "media.flac?sign=synthetic"
                        }]
                    }
                }
            }),
        ));
        let client = test_client(&server, Duration::from_secs(1));
        let id = SourceTrackId::new(MusicSource::Qq, "track_mid").expect("track ID");
        let media = tauri::async_runtime::block_on(client.resolve_media(MediaResolutionRequest {
            id: id.clone(),
            quality: QualityLevel::Lossless,
        }))
        .expect("resolve QQ media");
        assert_eq!(media.track_id, id);
        assert_eq!(media.quality.level, QualityLevel::Lossless);
        assert_eq!(media.quality.format.as_deref(), Some("flac"));
        assert!(media.expires_at_ms > now_ms());

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        let (path, query) = requests[0].target.split_once('?').expect("query string");
        assert_eq!(path, "/cgi-bin/musicu.fcg");
        let query: BTreeMap<String, String> =
            serde_urlencoded::from_str(query).expect("query parameters");
        assert!(query
            .get("sign")
            .is_some_and(|value| value.starts_with("zzc")));
        let data: Value = serde_json::from_str(
            query
                .get("data")
                .map(String::as_str)
                .expect("data parameter"),
        )
        .expect("data JSON");
        assert_eq!(
            data.pointer("/req_0/param/filename")
                .and_then(Value::as_array)
                .and_then(|values| values.first())
                .and_then(Value::as_str),
            Some("F000track_midtrack_mid.flac")
        );
        assert_eq!(
            data.pointer("/req_0/param/songmid")
                .and_then(Value::as_array)
                .and_then(|values| values.first())
                .and_then(Value::as_str),
            Some("track_mid")
        );
    }

    #[test]
    fn mock_media_restriction_is_not_a_transport_error() {
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 0,
                "req_0": {
                    "code": 0,
                    "data": {
                        "expiration": 120,
                        "sip": ["http://dl.stream.qqmusic.qq.com/"],
                        "midurlinfo": [{
                            "result": 104_003,
                            "subcode": 1,
                            "songmid": "track_mid",
                            "filename": "F000track_midtrack_mid.flac",
                            "purl": ""
                        }]
                    }
                }
            }),
        ));
        let client = test_client(&server, Duration::from_secs(1));
        let id = SourceTrackId::new(MusicSource::Qq, "track_mid").expect("track ID");
        let error = tauri::async_runtime::block_on(client.resolve_media(MediaResolutionRequest {
            id,
            quality: QualityLevel::Lossless,
        }))
        .expect_err("guest restriction must fail");
        assert_eq!(error.code, "qq_media_result_104003");
        assert_eq!(error.kind, AppErrorKind::Forbidden);
        assert!(!error.retryable);
    }

    #[test]
    fn mock_http_and_protocol_failures_have_stable_errors() {
        let server = MockServer::start(MockResponse::json(429, json!({ "code": 429 })));
        let client = test_client(&server, Duration::from_secs(1));
        let request = SearchRequest::new("test", SearchKind::Track, PageRequest::default())
            .expect("search request");
        let error = tauri::async_runtime::block_on(client.search(request.clone()))
            .expect_err("HTTP 429 must fail");
        assert_eq!(error.code, "qq_http_429");
        assert_eq!(error.kind, AppErrorKind::RateLimited);

        let server = MockServer::start(MockResponse::text(200, "not-json"));
        let client = test_client(&server, Duration::from_secs(1));
        let error = tauri::async_runtime::block_on(client.search(request))
            .expect_err("invalid JSON must fail");
        assert_eq!(error.code, "qq_invalid_json");
        assert_eq!(error.kind, AppErrorKind::Protocol);
        assert!(!error.message.contains("not-json"));
    }

    #[test]
    fn mock_timeout_is_classified_without_waiting_for_the_server() {
        let server = MockServer::start(MockResponse::delayed_json(
            json!({ "code": 0, "data": { "song": { "list": [] } } }),
            Duration::from_millis(200),
        ));
        let client = test_client(&server, Duration::from_millis(20));
        let request = SearchRequest::new("test", SearchKind::Track, PageRequest::default())
            .expect("search request");
        let error = tauri::async_runtime::block_on(client.search(request))
            .expect_err("delayed response must time out");
        assert_eq!(error.code, "qq_timeout");
        assert_eq!(error.kind, AppErrorKind::Timeout);
    }

    #[test]
    #[ignore = "live QQ Music API; run only with explicit authorization"]
    fn live_track_search_probe() {
        let client = QqClient::new().expect("QQ client");
        let request = SearchRequest::new(
            "test",
            SearchKind::Track,
            PageRequest::new(1, 1).expect("page"),
        )
        .expect("search request");
        let result = tauri::async_runtime::block_on(client.search(request)).expect("live search");
        assert_eq!(result.kind(), SearchKind::Track);
    }

    #[test]
    fn selects_songmid_or_songid_for_detail_requests() {
        let mid = song_detail_data("track_mid");
        assert_eq!(mid["songinfo"]["param"]["song_mid"], "track_mid");
        assert_eq!(mid["songinfo"]["param"]["song_id"], "");
        let numeric = song_detail_data("123");
        assert_eq!(numeric["songinfo"]["param"]["song_mid"], "");
        assert_eq!(numeric["songinfo"]["param"]["song_id"], "123");
    }

    #[test]
    fn validates_sources_and_classifies_errors() {
        let wrong = SourceTrackId::new(MusicSource::Netease, "123").expect("source ID");
        assert!(validate_track_source(&wrong).is_err());
        let error = http_error(StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(error.kind, AppErrorKind::RateLimited);
        assert!(error.retryable);
        assert_eq!(business_error(104003).code, "qq_business_104003");
    }

    #[test]
    fn unsupported_category_searches_fail_before_any_network_request() {
        let client = QqClient::new().expect("QQ client");
        for kind in [SearchKind::Artist, SearchKind::Album, SearchKind::Playlist] {
            let request =
                SearchRequest::new("test", kind, PageRequest::default()).expect("valid request");
            let error = tauri::async_runtime::block_on(client.search(request))
                .expect_err("category search is unsupported");
            assert_eq!(error.code, "provider_capability_unsupported");
            assert!(!error.retryable);
        }
    }
}
