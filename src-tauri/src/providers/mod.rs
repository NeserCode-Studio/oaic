use std::time::Duration;

use serde_json::Value;

pub(crate) mod async_util;
pub mod catalog;
pub(crate) mod lyrics;
pub mod media;
pub mod media_fetch;
pub mod netease;
pub mod provider;
pub mod qq;
pub mod registry;
#[cfg(test)]
mod test_support;

pub use async_util::CancellationToken;
pub use catalog::{
    next_request_id, AggregateSearchResult, CatalogService, CoverImage, ProviderSearchOutcome,
};
pub use media::{MediaResolutionRequest, MediaResolutionService, ResolvedMedia};
pub use media_fetch::MediaRateLimiter;
pub use provider::{
    AlbumDetail, ArtistDetail, MusicProvider, MvDetail, Page, PageRequest, PlaylistDetail,
    ProviderCapabilities, ProviderCapability, ProviderFuture, RadioDetail, RecommendationFeed,
    SearchKind, SearchRequest, SearchResults, TrackComments, UserPlaylists,
};
pub use registry::{ProviderDescriptor, ProviderRegistry};

#[derive(Debug, Clone)]
pub struct ApiResponse {
    pub status: u16,
    pub headers: Value,
    pub body: Value,
    pub latency_ms: u64,
}

pub(crate) fn parse_response(
    response: reqwest::blocking::Response,
    elapsed: Duration,
) -> Result<ApiResponse, reqwest::Error> {
    let status = response.status().as_u16();
    let headers = response_headers(&response);
    let latency_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    let body: Value = response.json()?;
    Ok(ApiResponse {
        status,
        headers,
        body,
        latency_ms,
    })
}

pub(crate) fn response_headers(response: &reqwest::blocking::Response) -> Value {
    let mut headers = serde_json::Map::new();
    for (name, value) in response.headers() {
        let name = name.to_string();
        let value = Value::String(value.to_str().unwrap_or_default().to_string());
        match headers.remove(&name) {
            Some(Value::Array(mut values)) => {
                values.push(value);
                headers.insert(name, Value::Array(values));
            }
            Some(previous) => {
                headers.insert(name, Value::Array(vec![previous, value]));
            }
            None => {
                headers.insert(name, value);
            }
        }
    }
    Value::Object(headers)
}
