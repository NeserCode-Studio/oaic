use std::{collections::BTreeSet, future::Future, pin::Pin};

use serde::{Deserialize, Serialize};

use crate::domain::{
    model::{Album, Artist, ArtistSummary, Lyrics, PlayHistoryEntry, Playlist, Track, UserProfile},
    AppError, AppErrorKind, MusicSource, SourceId, SourceTrackId,
};

use super::media::{MediaResolutionRequest, ResolvedMedia};

pub const DEFAULT_PAGE_SIZE: u32 = 20;
pub const MAX_PAGE_SIZE: u32 = 50;
const MAX_SEARCH_QUERY_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    Track,
    Artist,
    Album,
    Playlist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCapability {
    SearchTracks,
    SearchArtists,
    SearchAlbums,
    SearchPlaylists,
    TrackDetail,
    ArtistDetail,
    AlbumDetail,
    PlaylistDetail,
    Lyrics,
    MediaResolution,
    QrLogin,
    SmsLogin,
    CookieImport,
    UserLibrary,
    PlaylistWrite,
    Comments,
    Mv,
    Radio,
    Recommendations,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub operations: BTreeSet<ProviderCapability>,
}

impl ProviderCapabilities {
    pub fn supports(&self, capability: ProviderCapability) -> bool {
        self.operations.contains(&capability)
    }

    pub fn supports_search(&self, kind: SearchKind) -> bool {
        self.supports(search_capability(kind))
    }
}

impl<const N: usize> From<[ProviderCapability; N]> for ProviderCapabilities {
    fn from(operations: [ProviderCapability; N]) -> Self {
        Self {
            operations: operations.into_iter().collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRequest {
    pub page: u32,
    pub limit: u32,
}

impl PageRequest {
    pub fn new(page: u32, limit: u32) -> Result<Self, AppError> {
        let request = Self { page, limit };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> Result<(), AppError> {
        if self.page == 0 {
            return Err(AppError::invalid_input("page must start at 1"));
        }
        if !(1..=MAX_PAGE_SIZE).contains(&self.limit) {
            return Err(AppError::invalid_input(format!(
                "page size must be between 1 and {MAX_PAGE_SIZE}"
            )));
        }
        Ok(())
    }

    pub fn offset(self) -> u64 {
        u64::from(self.page.saturating_sub(1)) * u64::from(self.limit)
    }
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            page: 1,
            limit: DEFAULT_PAGE_SIZE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    pub kind: SearchKind,
    pub page: PageRequest,
}

impl SearchRequest {
    pub fn new(
        query: impl Into<String>,
        kind: SearchKind,
        page: PageRequest,
    ) -> Result<Self, AppError> {
        let request = Self {
            query: query.into().trim().to_string(),
            kind,
            page,
        };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> Result<(), AppError> {
        self.page.validate()?;
        if self.query.is_empty() {
            return Err(AppError::invalid_input("search query cannot be empty"));
        }
        if self.query.chars().count() > MAX_SEARCH_QUERY_CHARS {
            return Err(AppError::invalid_input(format!(
                "search query cannot exceed {MAX_SEARCH_QUERY_CHARS} characters"
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub limit: u32,
    pub total: Option<u64>,
    pub has_more: bool,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, request: PageRequest, total: Option<u64>) -> Self {
        let consumed = request.offset() + items.len() as u64;
        let has_more = total
            .map(|total| consumed < total)
            .unwrap_or(items.len() == request.limit as usize);
        Self {
            items,
            page: request.page,
            limit: request.limit,
            total,
            has_more,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "page", rename_all = "snake_case")]
pub enum SearchResults {
    #[serde(rename = "track")]
    Tracks(Page<Track>),
    #[serde(rename = "artist")]
    Artists(Page<Artist>),
    #[serde(rename = "album")]
    Albums(Page<Album>),
    #[serde(rename = "playlist")]
    Playlists(Page<Playlist>),
}

impl SearchResults {
    pub const fn kind(&self) -> SearchKind {
        match self {
            Self::Tracks(_) => SearchKind::Track,
            Self::Artists(_) => SearchKind::Artist,
            Self::Albums(_) => SearchKind::Album,
            Self::Playlists(_) => SearchKind::Playlist,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetail {
    pub artist: Artist,
    pub tracks: Page<Track>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetail {
    pub album: Album,
    pub tracks: Page<Track>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDetail {
    pub playlist: Playlist,
    pub tracks: Page<Track>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPlaylists {
    pub playlists: Page<Playlist>,
    pub favorite_playlist_id: Option<SourceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackComment {
    pub id: String,
    pub author_name: String,
    pub avatar_url: Option<String>,
    pub content: String,
    pub liked_count: u64,
    pub published_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackComments {
    pub track_id: SourceTrackId,
    pub comments: Page<TrackComment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MvDetail {
    pub id: SourceId,
    pub track_id: SourceTrackId,
    pub title: String,
    pub artists: Vec<ArtistSummary>,
    pub duration_ms: u64,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioStation {
    pub id: SourceId,
    pub name: String,
    pub description: Option<String>,
    pub cover_url: Option<String>,
    pub program_count: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioDetail {
    pub station: RadioStation,
    pub tracks: Page<Track>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecommendationFeed {
    pub source: MusicSource,
    pub title: String,
    pub reason: Option<String>,
    pub tracks: Page<Track>,
}

pub type ProviderFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send + 'a>>;

/// Object-safe read-only provider boundary. Temporary media URLs stay behind a
/// separate playback-facing contract so catalog commands cannot expose them.
pub trait MusicProvider: Send + Sync {
    fn source(&self) -> MusicSource;
    fn capabilities(&self) -> ProviderCapabilities;

    fn search(&self, request: SearchRequest) -> ProviderFuture<'_, SearchResults> {
        unsupported(self.source(), search_capability(request.kind))
    }

    fn track(&self, _id: SourceTrackId) -> ProviderFuture<'_, Track> {
        unsupported(self.source(), ProviderCapability::TrackDetail)
    }

    fn artist(&self, _id: SourceId, _page: PageRequest) -> ProviderFuture<'_, ArtistDetail> {
        unsupported(self.source(), ProviderCapability::ArtistDetail)
    }

    fn album(&self, _id: SourceId, _page: PageRequest) -> ProviderFuture<'_, AlbumDetail> {
        unsupported(self.source(), ProviderCapability::AlbumDetail)
    }

    fn playlist(&self, _id: SourceId, _page: PageRequest) -> ProviderFuture<'_, PlaylistDetail> {
        unsupported(self.source(), ProviderCapability::PlaylistDetail)
    }

    fn lyrics(&self, _id: SourceTrackId) -> ProviderFuture<'_, Lyrics> {
        unsupported(self.source(), ProviderCapability::Lyrics)
    }

    fn comments(
        &self,
        _id: SourceTrackId,
        _page: PageRequest,
    ) -> ProviderFuture<'_, TrackComments> {
        unsupported(self.source(), ProviderCapability::Comments)
    }

    fn mv(&self, _track_id: SourceTrackId) -> ProviderFuture<'_, MvDetail> {
        unsupported(self.source(), ProviderCapability::Mv)
    }

    fn radio(&self, _id: SourceId, _page: PageRequest) -> ProviderFuture<'_, RadioDetail> {
        unsupported(self.source(), ProviderCapability::Radio)
    }

    fn recommendations(&self, _page: PageRequest) -> ProviderFuture<'_, RecommendationFeed> {
        unsupported(self.source(), ProviderCapability::Recommendations)
    }

    fn user_profile(&self) -> ProviderFuture<'_, UserProfile> {
        unsupported(self.source(), ProviderCapability::UserLibrary)
    }

    fn user_playlists(&self, _page: PageRequest) -> ProviderFuture<'_, UserPlaylists> {
        unsupported(self.source(), ProviderCapability::UserLibrary)
    }

    fn favorites(&self, _page: PageRequest) -> ProviderFuture<'_, Page<Track>> {
        unsupported(self.source(), ProviderCapability::UserLibrary)
    }

    fn play_history(&self, _page: PageRequest) -> ProviderFuture<'_, Page<PlayHistoryEntry>> {
        unsupported(self.source(), ProviderCapability::UserLibrary)
    }

    fn resolve_media(&self, _request: MediaResolutionRequest) -> ProviderFuture<'_, ResolvedMedia> {
        unsupported(self.source(), ProviderCapability::MediaResolution)
    }
}

pub const fn search_capability(kind: SearchKind) -> ProviderCapability {
    match kind {
        SearchKind::Track => ProviderCapability::SearchTracks,
        SearchKind::Artist => ProviderCapability::SearchArtists,
        SearchKind::Album => ProviderCapability::SearchAlbums,
        SearchKind::Playlist => ProviderCapability::SearchPlaylists,
    }
}

fn unsupported<T>(
    source: MusicSource,
    capability: ProviderCapability,
) -> ProviderFuture<'static, T> {
    Box::pin(async move {
        let mut error = AppError::new(
            AppErrorKind::Unavailable,
            "provider_capability_unsupported",
            format!("provider does not support {capability:?}"),
        )
        .with_provider(source);
        error.retryable = false;
        Err(error)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_search_and_pagination_at_the_boundary() {
        let page = PageRequest::new(2, 20).expect("valid page");
        assert_eq!(page.offset(), 20);
        assert!(PageRequest::new(0, 20).is_err());
        assert!(PageRequest::new(1, 51).is_err());
        assert_eq!(PageRequest { page: 0, limit: 20 }.offset(), 0);
        assert!(PageRequest { page: 0, limit: 20 }.validate().is_err());
        assert!(SearchRequest::new("  ", SearchKind::Track, page).is_err());
        assert!(SearchRequest::new("x".repeat(201), SearchKind::Track, page).is_err());
        let request =
            SearchRequest::new("  晴天  ", SearchKind::Track, page).expect("valid search request");
        assert_eq!(request.query, "晴天");
        assert!(SearchRequest {
            query: String::new(),
            kind: SearchKind::Track,
            page,
        }
        .validate()
        .is_err());
    }

    #[test]
    fn computes_has_more_from_total_or_a_full_page() {
        let request = PageRequest::new(1, 2).expect("valid page");
        let page = Page::new(vec!["a", "b"], request, Some(3));
        assert!(page.has_more);
        let last_page = Page::new(vec!["c"], PageRequest::new(2, 2).expect("page"), Some(3));
        assert!(!last_page.has_more);
        let unknown_total = Page::new(vec!["a", "b"], request, None);
        assert!(unknown_total.has_more);
    }

    #[test]
    fn serializes_search_results_with_their_kind() {
        let page = Page::new(Vec::<Track>::new(), PageRequest::default(), Some(0));
        let value = serde_json::to_value(SearchResults::Tracks(page)).expect("serialize results");
        assert_eq!(value["kind"], "track");
        assert_eq!(value["page"]["items"], serde_json::json!([]));
    }
}
