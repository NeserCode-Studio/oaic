use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::{
    domain::{
        model::{Lyrics, Track},
        AppError, AppErrorKind, SourceId, SourceTrackId,
    },
    providers::{
        next_request_id, AggregateSearchResult, AlbumDetail, ArtistDetail, CancellationToken,
        CatalogService, CoverImage, MvDetail, PageRequest, PlaylistDetail, RadioDetail,
        RecommendationFeed, SearchRequest, TrackComments,
    },
};

use super::{require_app_window, require_main_window, CommandResult};

const MAX_ACTIVE_SEARCHES: usize = 8;
const MAX_REQUEST_ID_CHARS: usize = 96;
const MAX_CANCEL_TOMBSTONES: usize = 32;
const CANCEL_TOMBSTONE_TTL: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub struct SearchRequests {
    active: Mutex<BTreeMap<String, CancellationToken>>,
    cancelled: Mutex<BTreeMap<String, Instant>>,
}

impl SearchRequests {
    fn begin(self: &Arc<Self>, request_id: Option<String>) -> CommandResult<ActiveSearch> {
        let request_id = request_id.unwrap_or_else(next_request_id);
        validate_request_id(&request_id)?;
        let cancellation = CancellationToken::default();
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if active.contains_key(&request_id) {
            return Err(AppError::invalid_input(
                "search request ID is already active",
            ));
        }
        let mut cancelled = self
            .cancelled
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cancelled.retain(|_, created| created.elapsed() < CANCEL_TOMBSTONE_TTL);
        if cancelled.remove(&request_id).is_some() {
            cancellation.cancel();
            return Ok(ActiveSearch {
                owner: Arc::clone(self),
                request_id,
                cancellation,
                registered: false,
            });
        }
        if active.len() >= MAX_ACTIVE_SEARCHES {
            return Err(AppError::new(
                AppErrorKind::Unavailable,
                "too_many_active_searches",
                "too many searches are already running",
            ));
        }
        active.insert(request_id.clone(), cancellation.clone());
        drop(active);
        Ok(ActiveSearch {
            owner: Arc::clone(self),
            request_id,
            cancellation,
            registered: true,
        })
    }

    fn cancel(&self, request_id: &str) -> CommandResult<bool> {
        validate_request_id(request_id)?;
        let active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let cancellation = active.get(request_id).cloned();
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
            return Ok(true);
        }
        let mut cancelled = self
            .cancelled
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cancelled.retain(|_, created| created.elapsed() < CANCEL_TOMBSTONE_TTL);
        if cancelled.len() >= MAX_CANCEL_TOMBSTONES {
            if let Some(oldest) = cancelled
                .iter()
                .min_by_key(|(_, created)| *created)
                .map(|(request_id, _)| request_id.clone())
            {
                cancelled.remove(&oldest);
            }
        }
        cancelled.insert(request_id.to_string(), Instant::now());
        Ok(false)
    }
}

struct ActiveSearch {
    owner: Arc<SearchRequests>,
    request_id: String,
    cancellation: CancellationToken,
    registered: bool,
}

impl Drop for ActiveSearch {
    fn drop(&mut self) {
        if !self.registered {
            return;
        }
        self.owner
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.request_id);
    }
}

#[tauri::command]
pub async fn search_music(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    searches: tauri::State<'_, Arc<SearchRequests>>,
    request: SearchRequest,
    request_id: Option<String>,
    sources: Option<Vec<crate::domain::MusicSource>>,
) -> CommandResult<AggregateSearchResult> {
    require_main_window(&window)?;
    request.validate()?;
    if sources.as_ref().is_some_and(|sources| sources.is_empty()) {
        return Err(AppError::invalid_input(
            "sources must contain at least one provider",
        ));
    }
    for source in sources.iter().flatten() {
        service.provider(*source)?;
    }
    let active = searches.inner().clone().begin(request_id)?;
    let request_id = active.request_id.clone();
    Ok(service
        .search_with_id(
            request,
            request_id,
            sources.as_deref(),
            active.cancellation.clone(),
        )
        .await)
}

#[tauri::command]
pub fn cancel_search(
    window: tauri::WebviewWindow,
    searches: tauri::State<'_, Arc<SearchRequests>>,
    request_id: String,
) -> CommandResult<bool> {
    require_main_window(&window)?;
    searches.cancel(&request_id)
}

#[tauri::command]
pub async fn get_track(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    id: SourceTrackId,
) -> CommandResult<Track> {
    require_main_window(&window)?;
    service.provider(id.source)?.track(id).await
}

#[tauri::command]
pub async fn get_artist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    id: SourceId,
    page: PageRequest,
) -> CommandResult<ArtistDetail> {
    require_main_window(&window)?;
    page.validate()?;
    service.provider(id.source)?.artist(id, page).await
}

#[tauri::command]
pub async fn get_album(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    id: SourceId,
    page: PageRequest,
) -> CommandResult<AlbumDetail> {
    require_main_window(&window)?;
    page.validate()?;
    service.provider(id.source)?.album(id, page).await
}

#[tauri::command]
pub async fn get_playlist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    id: SourceId,
    page: PageRequest,
) -> CommandResult<PlaylistDetail> {
    require_main_window(&window)?;
    page.validate()?;
    service.provider(id.source)?.playlist(id, page).await
}

#[tauri::command]
pub async fn get_lyrics(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    id: SourceTrackId,
) -> CommandResult<Lyrics> {
    require_main_window(&window)?;
    service.lyrics(id).await
}

#[tauri::command]
pub async fn get_cover(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    source: crate::domain::MusicSource,
    url: String,
) -> CommandResult<CoverImage> {
    require_app_window(&window)?;
    service.cover(source, url).await
}

#[tauri::command]
pub fn get_provider_descriptors(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
) -> CommandResult<Vec<crate::providers::ProviderDescriptor>> {
    require_main_window(&window)?;
    Ok(service.provider_descriptors())
}

#[tauri::command]
pub async fn get_track_comments(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    id: SourceTrackId,
    page: PageRequest,
) -> CommandResult<TrackComments> {
    require_main_window(&window)?;
    page.validate()?;
    service.track_comments(id, page).await
}

#[tauri::command]
pub async fn get_track_mv(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    track_id: SourceTrackId,
) -> CommandResult<MvDetail> {
    require_main_window(&window)?;
    service.track_mv(track_id).await
}

#[tauri::command]
pub async fn get_radio(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    id: SourceId,
    page: PageRequest,
) -> CommandResult<RadioDetail> {
    require_main_window(&window)?;
    page.validate()?;
    service.radio(id, page).await
}

#[tauri::command]
pub async fn get_recommendations(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<CatalogService>>,
    source: crate::domain::MusicSource,
    page: PageRequest,
) -> CommandResult<RecommendationFeed> {
    require_main_window(&window)?;
    page.validate()?;
    service.recommendations(source, page).await
}

fn validate_request_id(request_id: &str) -> CommandResult<()> {
    if request_id.is_empty()
        || request_id.chars().count() > MAX_REQUEST_ID_CHARS
        || !request_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(AppError::invalid_input("invalid search request ID"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_request_ids_before_they_reach_logs() {
        assert!(validate_request_id("search-123_ABC").is_ok());
        for invalid in ["", "contains space", "query?secret=1", " slash "] {
            assert!(validate_request_id(invalid).is_err());
        }
        assert!(validate_request_id("x").is_ok());
        assert!(validate_request_id(&"x".repeat(MAX_REQUEST_ID_CHARS + 1)).is_err());
    }

    #[test]
    fn cancellation_targets_only_the_matching_active_search() {
        let searches = Arc::new(SearchRequests::default());
        let first = searches
            .begin(Some("first".to_string()))
            .expect("first search");
        let second = searches
            .begin(Some("second".to_string()))
            .expect("second search");
        assert!(searches.cancel("first").expect("cancel first"));
        assert!(first.cancellation.is_cancelled());
        assert!(!second.cancellation.is_cancelled());
        assert!(searches.begin(Some("first".to_string())).is_err());
        drop(first);
        assert!(!searches.cancel("first").expect("finished search is absent"));
        assert!(!searches.cancel("early").expect("record early cancellation"));
        let early = searches
            .begin(Some("early".to_string()))
            .expect("early search");
        assert!(early.cancellation.is_cancelled());
        assert!(!second.cancellation.is_cancelled());
    }
}
