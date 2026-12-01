use std::time::Duration;

use reqwest::{RequestBuilder, StatusCode};
use serde_json::{json, Value};

use crate::{
    domain::{
        model::{Lyrics, PlayHistoryEntry, QualityLevel, Track, UserProfile},
        AppError, AppErrorKind, MusicSource, SourceId, SourceTrackId,
    },
    providers::{
        media::{MediaResolutionRequest, ResolvedMedia},
        AlbumDetail, ArtistDetail, MusicProvider, Page, PageRequest, PlaylistDetail,
        ProviderCapabilities, ProviderCapability, ProviderFuture, SearchKind, SearchRequest,
        SearchResults, TrackComments, UserPlaylists,
    },
    security::session::AccountSessionStore,
};

use super::{crypto, device, mapper, API_USER_AGENT, BASE_URL, WEAPI_USER_AGENT};

const API_BASE_URL: &str = "https://interface.music.163.com";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const INTRODUCTION_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

struct AccountContext {
    id: String,
    cookie: String,
    csrf: String,
}

#[derive(Clone)]
pub struct NeteaseClient {
    client: reqwest::Client,
    api_base_url: String,
    web_base_url: String,
    session_store: Option<AccountSessionStore>,
    use_xeapi_media: bool,
    device_identity: device::DeviceIdentity,
}

impl NeteaseClient {
    pub fn new() -> Result<Self, AppError> {
        Self::with_base_urls(
            API_BASE_URL.to_string(),
            BASE_URL.to_string(),
            REQUEST_TIMEOUT,
        )
    }

    pub fn with_session_store(session_store: AccountSessionStore) -> Result<Self, AppError> {
        Self::with_media_options(
            API_BASE_URL.to_string(),
            BASE_URL.to_string(),
            REQUEST_TIMEOUT,
            Some(session_store),
            true,
        )
    }

    fn with_base_urls(
        api_base_url: String,
        web_base_url: String,
        request_timeout: Duration,
    ) -> Result<Self, AppError> {
        Self::with_base_urls_and_session_store(api_base_url, web_base_url, request_timeout, None)
    }

    fn with_base_urls_and_session_store(
        api_base_url: String,
        web_base_url: String,
        request_timeout: Duration,
        session_store: Option<AccountSessionStore>,
    ) -> Result<Self, AppError> {
        Self::with_media_options(
            api_base_url,
            web_base_url,
            request_timeout,
            session_store,
            false,
        )
    }

    fn with_media_options(
        api_base_url: String,
        web_base_url: String,
        request_timeout: Duration,
        session_store: Option<AccountSessionStore>,
        use_xeapi_media: bool,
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
            session_store,
            use_xeapi_media,
            device_identity: device::DeviceIdentity::generate(crate::providers::media::now_ms()),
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

    async fn post_eapi(&self, path: &str, mut payload: Value) -> Result<Value, AppError> {
        let timestamp = crate::providers::media::now_ms();
        let header = self
            .device_identity
            .eapi_header(timestamp, (timestamp % 1_000) as u16);
        let cookie = super::eapi_cookie_header(&header)
            .map_err(|_| transport_error(AppErrorKind::Internal, "netease_eapi_cookie_error"))?;
        payload["e_r"] = Value::Bool(false);
        payload["header"] = header;
        let params = crypto::encrypt_eapi(path, &payload)
            .map_err(|_| transport_error(AppErrorKind::Internal, "netease_crypto_error"))?;
        let suffix = path
            .strip_prefix("/api/")
            .ok_or_else(|| AppError::internal("invalid Netease EAPI path"))?;
        let request = self
            .client
            .post(format!("{}/eapi/{suffix}", self.api_base_url))
            .timeout(INTRODUCTION_TIMEOUT)
            .header(reqwest::header::USER_AGENT, API_USER_AGENT)
            .header(reqwest::header::COOKIE, cookie)
            .form(&[("params", params)]);
        send(request).await
    }

    async fn track_introduction(&self, id: u64) -> Result<Option<String>, AppError> {
        let ext_json = serde_json::to_string(&json!({
            "states": {
                "playingResource": {
                    "current": id.to_string(),
                    "scene": "songWiki"
                }
            }
        }))
        .map_err(|_| transport_error(AppErrorKind::Internal, "netease_wiki_ext_json"))?;
        let body = self
            .post_eapi(
                "/api/link/page/parent/relation/construct/info",
                json!({
                    "extJson": ext_json,
                    "positionCode": "songWikiMainPosition"
                }),
            )
            .await?;
        Ok(mapper::map_track_introduction(&body))
    }

    async fn post_account_weapi(
        &self,
        path: &str,
        mut payload: Value,
        account: &AccountContext,
    ) -> Result<Value, AppError> {
        payload["csrf_token"] = Value::String(account.csrf.clone());
        payload["e_r"] = Value::Bool(false);
        let form = crypto::encrypt(&payload)
            .map_err(|_| transport_error(AppErrorKind::Internal, "netease_crypto_error"))?;
        let request = self
            .client
            .post(weapi_url(&self.web_base_url, path)?)
            .header(reqwest::header::REFERER, BASE_URL)
            .header(reqwest::header::USER_AGENT, WEAPI_USER_AGENT)
            .header(reqwest::header::COOKIE, &account.cookie)
            .form(&[
                ("params", form.params.as_str()),
                ("encSecKey", form.enc_sec_key.as_str()),
            ]);
        send(request).await
    }

    #[cfg(windows)]
    fn require_account(&self) -> Result<AccountContext, AppError> {
        let store = self.session_store.as_ref().ok_or_else(|| {
            transport_error(AppErrorKind::Unauthorized, "netease_session_required")
        })?;
        let session = store
            .load("netease")
            .map_err(|_| {
                transport_error(AppErrorKind::Unauthorized, "netease_session_unavailable")
            })?
            .ok_or_else(|| {
                transport_error(AppErrorKind::Unauthorized, "netease_session_required")
            })?;
        let id = session
            .field("account_id")
            .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .ok_or_else(|| transport_error(AppErrorKind::Unauthorized, "netease_session_invalid"))?
            .to_string();
        let music_u = session
            .field("music_u")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                transport_error(AppErrorKind::Unauthorized, "netease_session_invalid")
            })?;
        let csrf = session.field("csrf").unwrap_or_default().to_string();
        let mut cookie = format!("MUSIC_U={music_u}");
        if !csrf.is_empty() {
            cookie.push_str(&format!("; __csrf={csrf}"));
        }
        Ok(AccountContext { id, cookie, csrf })
    }

    #[cfg(not(windows))]
    fn require_account(&self) -> Result<AccountContext, AppError> {
        Err(transport_error(
            AppErrorKind::Unauthorized,
            "netease_session_required",
        ))
    }

    async fn post_media(&self, path: &str, payload: Value) -> Result<Value, AppError> {
        let request = self
            .client
            .post(format!("{}{path}", self.api_base_url))
            .header(reqwest::header::REFERER, BASE_URL)
            .header(reqwest::header::USER_AGENT, WEAPI_USER_AGENT)
            .form(&payload);
        let request = if let Some(cookie) = self.account_cookie()? {
            request.header(reqwest::header::COOKIE, cookie)
        } else {
            request
        };
        send(request).await
    }

    #[cfg(windows)]
    fn account_cookie(&self) -> Result<Option<String>, AppError> {
        let Some(store) = &self.session_store else {
            return Ok(None);
        };
        let session = store.load("netease").map_err(|_| {
            transport_error(AppErrorKind::Unauthorized, "netease_session_unavailable")
        })?;
        let Some(session) = session else {
            return Ok(None);
        };
        let music_u = session
            .field("music_u")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                transport_error(AppErrorKind::Unauthorized, "netease_session_invalid")
            })?;
        let mut cookie = format!("MUSIC_U={music_u}");
        if let Some(csrf) = session.field("csrf").filter(|value| !value.is_empty()) {
            cookie.push_str(&format!("; __csrf={csrf}"));
        }
        Ok(Some(cookie))
    }

    #[cfg(not(windows))]
    fn account_cookie(&self) -> Result<Option<String>, AppError> {
        Ok(None)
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
            ProviderCapability::Comments,
            ProviderCapability::UserLibrary,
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
            let mut track = mapper::map_track_detail(&body)?;
            match self.track_introduction(id).await {
                Ok(introduction) => track.introduction = introduction,
                Err(error) => {
                    tracing::debug!(
                        code = %error.code,
                        "Netease song wiki introduction is unavailable"
                    );
                }
            }
            Ok(track)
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
                    "/api/song/lyric/v1",
                    json!({
                        "id": numeric_id,
                        "cp": false,
                        "tv": 0,
                        "lv": 0,
                        "rv": 0,
                        "kv": 0,
                        "yv": 0,
                        "ytv": 0,
                        "yrv": 0
                    }),
                )
                .await?;
            Ok(mapper::map_lyrics(&body, id))
        })
    }

    fn comments(&self, id: SourceTrackId, page: PageRequest) -> ProviderFuture<'_, TrackComments> {
        Box::pin(async move {
            page.validate()?;
            let numeric_id = numeric_track_id(&id)?;
            let body = self
                .post_weapi(
                    &format!("/api/v1/resource/comments/R_SO_4_{numeric_id}"),
                    json!({
                        "rid": numeric_id,
                        "limit": page.limit,
                        "offset": page.offset(),
                        "beforeTime": 0
                    }),
                )
                .await?;
            mapper::map_track_comments(&body, id, page)
        })
    }

    fn user_profile(&self) -> ProviderFuture<'_, UserProfile> {
        Box::pin(async move {
            let account = self.require_account()?;
            let body = self
                .post_account_weapi("/api/w/nuser/account/get", json!({}), &account)
                .await?;
            let profile = mapper::map_user_profile(&body)?;
            let detail = self
                .post_account_weapi(
                    &format!("/api/v1/user/detail/{}", account.id),
                    json!({}),
                    &account,
                )
                .await;
            let mut profile = match detail {
                Ok(body) => mapper::map_user_profile(&body),
                Err(_) => Ok(profile),
            }?;
            if let Ok(body) = self
                .post_account_weapi(
                    "/api/music-vip-membership/front/vip/info",
                    json!({}),
                    &account,
                )
                .await
            {
                profile = mapper::merge_user_vip_info(profile, &body);
            }
            Ok(profile)
        })
    }

    fn user_playlists(&self, page: PageRequest) -> ProviderFuture<'_, UserPlaylists> {
        Box::pin(async move {
            page.validate()?;
            let account = self.require_account()?;
            let body = self
                .post_account_weapi(
                    "/api/user/playlist",
                    json!({
                        "uid": account.id,
                        "limit": page.limit,
                        "offset": page.offset(),
                        "includeVideo": true
                    }),
                    &account,
                )
                .await?;
            mapper::map_user_playlists(&body, page, &account.id)
        })
    }

    fn favorites(&self, page: PageRequest) -> ProviderFuture<'_, Page<Track>> {
        Box::pin(async move {
            page.validate()?;
            let account = self.require_account()?;
            let body = self
                .post_account_weapi(
                    "/api/user/playlist",
                    json!({
                        "uid": account.id,
                        "limit": 50,
                        "offset": 0,
                        "includeVideo": true
                    }),
                    &account,
                )
                .await?;
            let id = mapper::map_favorite_playlist_id(&body)?;
            let id = numeric_source_id(&id)?;
            let body = self
                .post_account_weapi(
                    "/api/v6/playlist/detail",
                    json!({ "id": id, "n": 100000, "s": 8 }),
                    &account,
                )
                .await?;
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
            Ok(Page::new(items, page, Some(total)))
        })
    }

    fn play_history(&self, page: PageRequest) -> ProviderFuture<'_, Page<PlayHistoryEntry>> {
        Box::pin(async move {
            page.validate()?;
            let account = self.require_account()?;
            let body = self
                .post_account_weapi(
                    "/api/v1/play/record",
                    json!({ "uid": account.id, "type": 1 }),
                    &account,
                )
                .await?;
            mapper::map_play_history(&body, page)
        })
    }

    fn resolve_media(&self, request: MediaResolutionRequest) -> ProviderFuture<'_, ResolvedMedia> {
        Box::pin(async move {
            let id = numeric_track_id(&request.id)?;
            let body = if self.use_xeapi_media {
                let store = self.session_store.clone().ok_or_else(|| {
                    transport_error(AppErrorKind::Internal, "netease_session_store_missing")
                })?;
                let quality = request.quality;
                tauri::async_runtime::spawn_blocking(move || {
                    let client =
                        super::NeteaseDeviceClient::with_session_store(store).map_err(|_| {
                            transport_error(
                                AppErrorKind::Unavailable,
                                "netease_media_device_unavailable",
                            )
                        })?;
                    let response =
                        client
                            .resolve_media(id, netease_level(quality))
                            .map_err(|_| {
                                transport_error(
                                    AppErrorKind::Unavailable,
                                    "netease_media_v1_unavailable",
                                )
                            })?;
                    let status = StatusCode::from_u16(response.status)
                        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                    if !status.is_success() {
                        return Err(http_error(status));
                    }
                    Ok(response.body)
                })
                .await
                .map_err(|_| {
                    transport_error(AppErrorKind::Internal, "netease_media_task_failed")
                })??
            } else {
                let bitrate = netease_bitrate(request.quality);
                self.post_media(
                    "/api/song/enhance/player/url",
                    json!({
                        "ids": format!("[{id}]"),
                        "br": bitrate
                    }),
                )
                .await?
            };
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

fn netease_level(quality: QualityLevel) -> &'static str {
    match quality {
        QualityLevel::Lossless => "lossless",
        QualityLevel::High => "exhigh",
        _ => "standard",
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
    fn lyric_requests_enable_word_level_tracks() {
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 200,
                "lrc": { "lyric": "[00:01.00]Fallback" },
                "yrc": { "lyric": "[1000,1000](0,200,0)你(200,300,0)好" }
            }),
        ));
        let client = test_client(&server, Duration::from_secs(1));
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let lyrics =
            tauri::async_runtime::block_on(client.lyrics(id.clone())).expect("fetch lyrics");
        assert_eq!(lyrics.track_id, id);
        assert_eq!(lyrics.original[0].words.len(), 2);

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].target.starts_with("/api/song/lyric/v1?"));
        let query = requests[0]
            .target
            .split_once('?')
            .map(|(_, query)| query)
            .unwrap_or_default();
        let query: BTreeMap<String, String> =
            serde_urlencoded::from_str(query).expect("lyric query");
        assert_eq!(query.get("id").map(String::as_str), Some("123"));
        assert_eq!(query.get("yv").map(String::as_str), Some("0"));
        assert_eq!(query.get("ytv").map(String::as_str), Some("0"));
        assert_eq!(query.get("yrv").map(String::as_str), Some("0"));
    }

    #[test]
    fn comment_requests_use_the_song_comment_weapi_route() {
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 200,
                "total": 1,
                "more": false,
                "comments": [{
                    "commentId": 9001,
                    "content": "Mock comment",
                    "likedCount": 2,
                    "user": { "nickname": "Listener" }
                }]
            }),
        ));
        let client = test_client(&server, Duration::from_secs(1));
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let comments = tauri::async_runtime::block_on(
            client.comments(id.clone(), PageRequest::new(2, 20).expect("page request")),
        )
        .expect("fetch comments");
        assert_eq!(comments.track_id, id);
        assert_eq!(comments.comments.page, 2);
        assert_eq!(comments.comments.items[0].content, "Mock comment");

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].target, "/weapi/v1/resource/comments/R_SO_4_123");
        let form: BTreeMap<String, String> =
            serde_urlencoded::from_bytes(&requests[0].body).expect("comment form");
        assert!(form.contains_key("params"));
        assert!(form.contains_key("encSecKey"));
    }

    #[test]
    fn track_detail_merges_the_song_wiki_introduction_from_eapi() {
        let server = MockServer::start_sequence(vec![
            MockResponse::json(
                200,
                json!({
                    "code": 200,
                    "songs": [{
                        "id": 123,
                        "name": "Mock track",
                        "ar": [{ "id": 10, "name": "Artist" }],
                        "al": {
                            "id": 20,
                            "name": "Album",
                            "picUrl": "https://p1.music.126.net/cover.jpg"
                        },
                        "dt": 245000
                    }]
                }),
            ),
            MockResponse::json(
                200,
                json!({
                    "code": 200,
                    "data": {
                        "blocks": [{
                            "rnData": {
                                "blocks": [{
                                    "blockCode": "wikiSubBlockSongInfoVo",
                                    "blockInfo": {
                                        "desc": "这是一段来自歌曲百科的简介。"
                                    }
                                }]
                            }
                        }]
                    }
                }),
            ),
        ]);
        let client = test_client(&server, Duration::from_secs(1));
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let track = tauri::async_runtime::block_on(client.track(id)).expect("fetch track");

        assert_eq!(
            track.introduction.as_deref(),
            Some("这是一段来自歌曲百科的简介。")
        );
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].target, "/weapi/v3/song/detail");
        assert_eq!(
            requests[1].target,
            "/eapi/link/page/parent/relation/construct/info"
        );
        assert_eq!(requests[1].method, "POST");
        assert!(requests[1].headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("cookie") && value.contains("deviceId=")
        }));
        assert!(requests[1].headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("user-agent") && value == API_USER_AGENT
        }));
        let form: BTreeMap<String, String> =
            serde_urlencoded::from_bytes(&requests[1].body).expect("song wiki form");
        assert!(form.get("params").is_some_and(|params| !params.is_empty()));
    }

    #[test]
    fn xeapi_quality_levels_match_the_maintained_api() {
        assert_eq!(netease_level(QualityLevel::Standard), "standard");
        assert_eq!(netease_level(QualityLevel::High), "exhigh");
        assert_eq!(netease_level(QualityLevel::Lossless), "lossless");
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

    #[cfg(windows)]
    #[test]
    fn media_resolution_reloads_account_session_without_restarting_the_client() {
        use crate::security::session::AccountSession;
        use std::{fs, path::PathBuf, process};

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent")
            .join("tmp")
            .join("netease-media-session-tests")
            .join(process::id().to_string());
        let _ = fs::remove_dir_all(&root);
        let store = AccountSessionStore::new(&root).expect("create session store");
        let server = MockServer::start(MockResponse::json(
            200,
            json!({
                "code": 200,
                "data": [{
                    "code": 200,
                    "url": "https://p1.music.126.net/media.mp3?sign=synthetic",
                    "br": 128_000,
                    "type": "mp3",
                    "expi": 120
                }]
            }),
        ));
        let client = NeteaseClient::with_base_urls_and_session_store(
            server.url(),
            server.url(),
            Duration::from_secs(1),
            Some(store.clone()),
        )
        .expect("session-aware client");
        let resolve = || {
            let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
            tauri::async_runtime::block_on(client.resolve_media(MediaResolutionRequest {
                id,
                quality: QualityLevel::Standard,
            }))
            .expect("resolve media")
        };

        resolve();
        let mut session = AccountSession::new("netease", 1_000, None).expect("new session");
        session
            .insert("music_u", "synthetic-account")
            .expect("insert account token");
        session
            .insert("csrf", "synthetic-csrf")
            .expect("insert CSRF token");
        store.save(&session).expect("save account session");
        resolve();
        store.logout("netease").expect("remove account session");
        resolve();

        let requests = server.requests();
        let cookie = |index: usize| {
            requests[index]
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("cookie"))
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(cookie(0), None);
        let authenticated = cookie(1).expect("account cookie");
        assert!(authenticated.contains("MUSIC_U=synthetic-account"));
        assert!(authenticated.contains("__csrf=synthetic-csrf"));
        assert_eq!(cookie(2), None);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn catalog_requests_remain_guest_with_a_stored_media_session() {
        use crate::security::session::AccountSession;
        use std::{fs, path::PathBuf, process};

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent")
            .join("tmp")
            .join("netease-catalog-session-tests")
            .join(process::id().to_string());
        let _ = fs::remove_dir_all(&root);
        let store = AccountSessionStore::new(&root).expect("create session store");
        let mut session = AccountSession::new("netease", 1_000, None).expect("new session");
        session
            .insert("music_u", "synthetic-account")
            .expect("insert account token");
        store.save(&session).expect("save account session");
        let server = MockServer::start(MockResponse::json(
            200,
            json!({ "code": 200, "result": { "songs": [] } }),
        ));
        let client = NeteaseClient::with_base_urls_and_session_store(
            server.url(),
            server.url(),
            Duration::from_secs(1),
            Some(store),
        )
        .expect("session-aware client");
        let request = SearchRequest::new("test", SearchKind::Track, PageRequest::default())
            .expect("search request");
        tauri::async_runtime::block_on(client.search(request)).expect("guest search");
        assert!(server.requests()[0]
            .headers
            .iter()
            .all(|(name, _)| !name.eq_ignore_ascii_case("cookie")));
        let _ = fs::remove_dir_all(root);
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
