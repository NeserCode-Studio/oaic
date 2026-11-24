use std::time::Duration;

use reqwest::{RequestBuilder, StatusCode};
use serde_json::{json, Value};

use crate::{
    domain::{
        model::{Lyrics, QualityLevel, Track},
        AppError, AppErrorKind, MusicSource, SourceId, SourceTrackId,
    },
    providers::{
        media::{MediaResolutionRequest, ResolvedMedia},
        AlbumDetail, ArtistDetail, MusicProvider, Page, PageRequest, PlaylistDetail,
        ProviderCapabilities, ProviderCapability, ProviderFuture, SearchKind, SearchRequest,
        SearchResults,
    },
};

use super::{crypto, mapper, BASE_URL, WEAPI_USER_AGENT};

const API_BASE_URL: &str = "https://interface.music.163.com";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone)]
pub struct NeteaseClient {
    client: reqwest::Client,
    api_base_url: String,
    web_base_url: String,
}

impl NeteaseClient {
    pub fn new() -> Result<Self, AppError> {
        Self::with_base_urls(
            API_BASE_URL.to_string(),
            BASE_URL.to_string(),
            REQUEST_TIMEOUT,
        )
    }

    fn with_base_urls(
        api_base_url: String,
        web_base_url: String,
        request_timeout: Duration,
    ) -> Result<Self, AppError> {
        let client = reqwest::Client::builder()
            .cookie_store(false)
            .timeout(request_timeout)
            .build()
            .map_err(|_| transport_error(AppErrorKind::Internal, "netease_client_init"))?;
        Ok(Self {
            client,
            api_base_url,
            web_base_url,
        })
    }

    async fn track_details(&self, ids: &[u64]) -> Result<Vec<Track>, AppError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let payload = track_detail_payload(ids)?;
        let body = self.post_weapi("/api/v3/song/detail", payload).await?;
        mapper::map_track_details(&body)
    }

    async fn post_api(&self, path: &str, payload: Value) -> Result<Value, AppError> {
        let request = self
            .client
            .post(format!("{}{path}", self.api_base_url))
            .header(reqwest::header::REFERER, BASE_URL)
            .header(reqwest::header::USER_AGENT, WEAPI_USER_AGENT)
            .form(&payload);
        send(request).await
    }

    async fn post_api_query(&self, path: &str, payload: Value) -> Result<Value, AppError> {
        let request = self
            .client
            .post(format!("{}{path}", self.api_base_url))
            .header(reqwest::header::REFERER, BASE_URL)
            .header(reqwest::header::USER_AGENT, WEAPI_USER_AGENT)
            .query(&payload);
        send(request).await
    }

    async fn post_weapi(&self, path: &str, mut payload: Value) -> Result<Value, AppError> {
        payload["csrf_token"] = Value::String(String::new());
        payload["e_r"] = Value::Bool(false);
        let form = crypto::encrypt(&payload)
            .map_err(|_| transport_error(AppErrorKind::Internal, "netease_crypto_error"))?;
        let request = self
            .client
            .post(weapi_url(&self.web_base_url, path)?)
            .header(reqwest::header::REFERER, BASE_URL)
            .header(reqwest::header::USER_AGENT, WEAPI_USER_AGENT)
            .form(&[
                ("params", form.params.as_str()),
                ("encSecKey", form.enc_sec_key.as_str()),
            ]);
        send(request).await
    }
}

impl MusicProvider for NeteaseClient {
    fn source(&self) -> MusicSource {
        MusicSource::Netease
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::from([
            ProviderCapability::SearchTracks,
            ProviderCapability::SearchArtists,
            ProviderCapability::SearchAlbums,
            ProviderCapability::SearchPlaylists,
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
            let search_type = match kind {
                SearchKind::Track => 1,
                SearchKind::Album => 10,
                SearchKind::Artist => 100,
                SearchKind::Playlist => 1000,
            };
            let body = self
                .post_api(
                    "/api/cloudsearch/pc",
                    json!({
                        "s": request.query,
                        "type": search_type,
                        "limit": page.limit,
                        "offset": page.offset(),
                        "total": true
                    }),
                )
                .await?;
            mapper::map_search(&body, kind, page)
        })
    }

    fn track(&self, id: SourceTrackId) -> ProviderFuture<'_, Track> {
        Box::pin(async move {
            let id = numeric_track_id(&id)?;
            let body = self
                .post_weapi("/api/v3/song/detail", track_detail_payload(&[id])?)
                .await?;
            mapper::map_track_detail(&body)
        })
    }

    fn artist(&self, id: SourceId, page: PageRequest) -> ProviderFuture<'_, ArtistDetail> {
        Box::pin(async move {
            page.validate()?;
            let id = numeric_source_id(&id)?;
            let body = self
                .post_weapi(&format!("/api/v1/artist/{id}"), json!({}))
                .await?;
            mapper::map_artist_detail(&body, page)
        })
    }

    fn album(&self, id: SourceId, page: PageRequest) -> ProviderFuture<'_, AlbumDetail> {
        Box::pin(async move {
            page.validate()?;
            let id = numeric_source_id(&id)?;
            let body = self
                .post_weapi(&format!("/api/v1/album/{id}"), json!({}))
                .await?;
            mapper::map_album_detail(&body, page)
        })
    }

    fn playlist(&self, id: SourceId, page: PageRequest) -> ProviderFuture<'_, PlaylistDetail> {
        Box::pin(async move {
            page.validate()?;
            let id = numeric_source_id(&id)?;
            let body = self
                .post_api(
                    "/api/v6/playlist/detail",
                    json!({ "id": id, "n": 100000, "s": 8 }),
                )
                .await?;
            let playlist = mapper::map_playlist_summary(&body)?;
            let (ids, total) = mapper::map_playlist_track_page(&body, page)?;
            let numeric_ids = ids
                .iter()
                .map(|id| parse_numeric_id(id))
                .collect::<Result<Vec<_>, _>>()?;
            let mut items = self.track_details(&numeric_ids).await?;
            items.sort_by_key(|track| {
                track
                    .id
                    .native_id
                    .parse::<u64>()
                    .ok()
                    .and_then(|id| numeric_ids.iter().position(|candidate| *candidate == id))
                    .unwrap_or(numeric_ids.len())
            });
            Ok(PlaylistDetail {
                playlist,
                tracks: Page::new(items, page, Some(total)),
            })
        })
    }

    fn lyrics(&self, id: SourceTrackId) -> ProviderFuture<'_, Lyrics> {
        Box::pin(async move {
            let numeric_id = numeric_track_id(&id)?;
            let body = self
                .post_api_query(
                    "/api/song/lyric",
                    json!({
                        "id": numeric_id,
                        "tv": -1,
                        "lv": -1,
                        "rv": -1,
                        "kv": -1,
                        "_nmclfl": 1
                    }),
                )
                .await?;
            Ok(mapper::map_lyrics(&body, id))
        })
    }

    fn resolve_media(&self, request: MediaResolutionRequest) -> ProviderFuture<'_, ResolvedMedia> {
        Box::pin(async move {
            let id = numeric_track_id(&request.id)?;
            let bitrate = netease_bitrate(request.quality);
            let body = self
                .post_api(
                    "/api/song/enhance/player/url",
                    json!({
                        "ids": format!("[{id}]"),
                        "br": bitrate
                    }),
                )
                .await?;
            mapper::map_media_resolution(&body, request.id, request.quality)
        })
    }
}

fn netease_bitrate(quality: QualityLevel) -> u64 {
    match quality {
        QualityLevel::Lossless => 999_000,
        QualityLevel::High => 320_000,
        _ => 128_000,
    }
}

fn track_detail_payload(ids: &[u64]) -> Result<Value, AppError> {
    let ids = ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>();
    let c = serde_json::to_string(&ids)
        .map_err(|_| transport_error(AppErrorKind::Internal, "netease_request_serialization"))?;
    Ok(json!({ "c": c }))
}

fn weapi_url(base_url: &str, path: &str) -> Result<String, AppError> {
    let suffix = path
        .strip_prefix("/api/")
        .ok_or_else(|| AppError::internal("invalid Netease WeAPI path"))?;
    Ok(format!("{base_url}/weapi/{suffix}"))
}

fn numeric_source_id(id: &SourceId) -> Result<u64, AppError> {
    if id.source != MusicSource::Netease {
        return Err(
            AppError::invalid_input("source must be Netease").with_provider(MusicSource::Netease)
        );
    }
    parse_numeric_id(&id.native_id)
}

fn numeric_track_id(id: &SourceTrackId) -> Result<u64, AppError> {
    if id.source != MusicSource::Netease {
        return Err(AppError::invalid_input("track source must be Netease")
            .with_provider(MusicSource::Netease));
    }
    parse_numeric_id(&id.native_id)
}

fn parse_numeric_id(id: &str) -> Result<u64, AppError> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(AppError::invalid_input("Netease ID must be numeric")
            .with_provider(MusicSource::Netease));
    }
    id.parse::<u64>()
        .map_err(|_| AppError::invalid_input("Netease ID is outside the supported range"))
        .map_err(|error| error.with_provider(MusicSource::Netease))
}

async fn send(request: RequestBuilder) -> Result<Value, AppError> {
    let response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            transport_error(AppErrorKind::Timeout, "netease_timeout")
        } else {
            transport_error(AppErrorKind::Unavailable, "netease_transport_error")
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
            "netease_response_too_large",
        ));
    }
    let bytes = response.bytes().await.map_err(|error| {
        if error.is_timeout() {
            transport_error(AppErrorKind::Timeout, "netease_timeout")
        } else {
            transport_error(AppErrorKind::Unavailable, "netease_response_error")
        }
    })?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(transport_error(
            AppErrorKind::Protocol,
            "netease_response_too_large",
        ));
    }
    let body: Value = serde_json::from_slice(&bytes)
        .map_err(|_| transport_error(AppErrorKind::Protocol, "netease_invalid_json"))?;
    if let Some(code) = body.get("code").and_then(Value::as_i64) {
        if code != 200 {
            return Err(business_error(code));
        }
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
    transport_error(kind, format!("netease_http_{}", status.as_u16()))
}

fn business_error(code: i64) -> AppError {
    let kind = match code {
        301 => AppErrorKind::Unauthorized,
        404 => AppErrorKind::NotFound,
        429 => AppErrorKind::RateLimited,
        500..=599 => AppErrorKind::Unavailable,
        _ => AppErrorKind::Protocol,
    };
    transport_error(kind, format!("netease_business_{code}"))
}

fn transport_error(kind: AppErrorKind, code: impl Into<String>) -> AppError {
    AppError::new(kind, code, "Netease Music request failed").with_provider(MusicSource::Netease)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{
        media::{now_ms, MediaResolutionRequest},
        test_support::{MockResponse, MockServer},
    };
    use std::collections::BTreeMap;

    fn test_client(server: &MockServer, timeout: Duration) -> NeteaseClient {
        NeteaseClient::with_base_urls(server.url(), server.url(), timeout)
            .expect("test Netease client")
    }

    #[test]
    fn mock_cloudsearch_sends_the_form_and_maps_track_covers() {
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 200,
                "result": {
                    "songCount": 4,
                    "songs": [{
                        "id": 123,
                        "name": "Mock track",
                        "ar": [{ "id": 10, "name": "Artist" }],
                        "al": {
                            "id": 20,
                            "name": "Album",
                            "picUrl": "https://p1.music.126.net/cover.jpg"
                        },
                        "dt": 123456
                    }]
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
        assert_eq!(result.items[0].title, "Mock track");
        assert_eq!(
            result.items[0]
                .album
                .as_ref()
                .and_then(|album| album.cover_url.as_deref()),
            Some("https://p1.music.126.net/cover.jpg")
        );

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].target, "/api/cloudsearch/pc");
        let form: BTreeMap<String, String> =
            serde_urlencoded::from_bytes(&requests[0].body).expect("form body");
        assert_eq!(form.get("s").map(String::as_str), Some("mock query"));
        assert_eq!(form.get("type").map(String::as_str), Some("1"));
        assert_eq!(form.get("limit").map(String::as_str), Some("2"));
        assert_eq!(form.get("offset").map(String::as_str), Some("2"));
    }

    #[test]
    fn mock_media_resolution_sends_the_bitrate_and_maps_the_url() {
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 200,
                "data": [{
                    "code": 200,
                    "url": "https://p1.music.126.net/media.flac?sign=synthetic",
                    "br": 999_000,
                    "type": "flac",
                    "sr": 44_100,
                    "expi": 120,
                    "size": 1_083_172
                }]
            }),
        ));
        let client = test_client(&server, Duration::from_secs(1));
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let media = tauri::async_runtime::block_on(client.resolve_media(MediaResolutionRequest {
            id: id.clone(),
            quality: QualityLevel::Lossless,
        }))
        .expect("resolve Netease media");
        assert_eq!(media.track_id, id);
        assert_eq!(media.requested_quality, QualityLevel::Lossless);
        assert_eq!(media.quality.level, QualityLevel::Lossless);
        assert_eq!(media.quality.format.as_deref(), Some("flac"));
        assert_eq!(media.quality.bitrate_kbps, Some(999));
        assert_eq!(media.size_bytes, Some(1_083_172));
        assert!(media.expires_at_ms > now_ms());
        assert_eq!(format!("{:?}", media.url), "MediaUrl(<redacted>)");

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].target, "/api/song/enhance/player/url");
        let form: BTreeMap<String, String> =
            serde_urlencoded::from_bytes(&requests[0].body).expect("form body");
        assert_eq!(form.get("ids").map(String::as_str), Some("[123]"));
        assert_eq!(form.get("br").map(String::as_str), Some("999000"));
    }

    #[test]
    fn mock_http_and_protocol_failures_have_stable_errors() {
        let server = MockServer::start(MockResponse::json(429, json!({ "code": 429 })));
        let client = test_client(&server, Duration::from_secs(1));
        let request = SearchRequest::new("test", SearchKind::Track, PageRequest::default())
            .expect("search request");
        let error = tauri::async_runtime::block_on(client.search(request.clone()))
            .expect_err("HTTP 429 must fail");
        assert_eq!(error.code, "netease_http_429");
        assert_eq!(error.kind, AppErrorKind::RateLimited);
        assert!(!error.message.contains("429"));

        let server = MockServer::start(MockResponse::text(200, "not-json"));
        let client = test_client(&server, Duration::from_secs(1));
        let error = tauri::async_runtime::block_on(client.search(request))
            .expect_err("invalid JSON must fail");
        assert_eq!(error.code, "netease_invalid_json");
        assert_eq!(error.kind, AppErrorKind::Protocol);
        assert!(!error.message.contains("not-json"));
    }

    #[test]
    fn mock_timeout_is_classified_without_waiting_for_the_server() {
        let server = MockServer::start(MockResponse::delayed_json(
            json!({ "code": 200, "result": { "songs": [] } }),
            Duration::from_millis(200),
        ));
        let client = test_client(&server, Duration::from_millis(20));
        let request = SearchRequest::new("test", SearchKind::Track, PageRequest::default())
            .expect("search request");
        let error = tauri::async_runtime::block_on(client.search(request))
            .expect_err("delayed response must time out");
        assert_eq!(error.code, "netease_timeout");
        assert_eq!(error.kind, AppErrorKind::Timeout);
    }

    #[test]
    #[ignore = "live Netease API; run only with explicit authorization"]
    fn live_cloudsearch_probe() {
        let client = NeteaseClient::new().expect("Netease client");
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
    fn builds_reference_shaped_requests() {
        assert_eq!(
            weapi_url(BASE_URL, "/api/v3/song/detail").expect("WeAPI URL"),
            "https://music.163.com/weapi/v3/song/detail"
        );
        assert!(weapi_url(BASE_URL, "/other/v3/song/detail").is_err());
        assert_eq!(
            track_detail_payload(&[123, 456]).expect("track payload"),
            json!({ "c": r#"[{"id":123},{"id":456}]"# })
        );
    }

    #[test]
    fn validates_numeric_source_scoped_ids() {
        let wrong_source = SourceTrackId::new(MusicSource::Qq, "123").expect("QQ ID");
        assert!(numeric_track_id(&wrong_source).is_err());
        let non_numeric = SourceTrackId::new(MusicSource::Netease, "song_123")
            .expect("syntactically valid source ID");
        assert!(numeric_track_id(&non_numeric).is_err());
        assert!(parse_numeric_id("18446744073709551616").is_err());
        assert_eq!(parse_numeric_id("123").expect("numeric ID"), 123);
    }

    #[test]
    fn classifies_failures_without_exposing_response_material() {
        let error = http_error(StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(error.kind, AppErrorKind::RateLimited);
        assert_eq!(error.code, "netease_http_429");
        assert!(error.retryable);
        let business = business_error(301);
        assert_eq!(business.kind, AppErrorKind::Unauthorized);
        assert_eq!(business.provider, Some(MusicSource::Netease));
        assert!(!business.message.contains("Cookie"));
    }
}
