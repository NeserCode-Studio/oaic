use std::{collections::BTreeSet, sync::Arc};

use serde::{Deserialize, Serialize};

use crate::{
    domain::{
        model::{SourceTrackLink, Track},
        AppError, AppErrorKind, MusicSource, SourceTrackId,
    },
    providers::{
        next_request_id, CancellationToken, CatalogService, PageRequest, SearchKind, SearchRequest,
        SearchResults,
    },
    storage::{Database, SourceTrackLinkStore},
};

const MATCH_PAGE_SIZE: u32 = 20;
const MAX_MATCH_CANDIDATES: usize = 8;
const MEDIUM_CONFIDENCE: f32 = 0.72;
const HIGH_CONFIDENCE: f32 = 0.88;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchConfidence {
    High,
    Medium,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMatchCandidate {
    pub track: Track,
    pub confidence: f32,
    pub level: MatchConfidence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMatchResults {
    pub source: MusicSource,
    pub candidates: Vec<TrackMatchCandidate>,
}

pub struct TrackMatchService {
    catalog: Arc<CatalogService>,
    store: SourceTrackLinkStore,
}

impl TrackMatchService {
    pub fn new(catalog: Arc<CatalogService>, database: Arc<Database>) -> Self {
        Self {
            catalog,
            store: SourceTrackLinkStore::new(database),
        }
    }

    pub async fn find(&self, track: Track) -> Result<TrackMatchResults, AppError> {
        validate_track(&track)?;
        let source = other_source(track.id.source);
        let existing = self.links(track.id.clone()).await?;
        let linked: BTreeSet<String> = existing
            .into_iter()
            .map(|link| {
                if link.left == track.id {
                    link.right.to_string()
                } else {
                    link.left.to_string()
                }
            })
            .collect();
        let query = match_query(&track);
        let request = SearchRequest::new(
            query,
            SearchKind::Track,
            PageRequest::new(1, MATCH_PAGE_SIZE)?,
        )?;
        let result = self
            .catalog
            .search_with_id(
                request,
                next_request_id(),
                Some(&[source]),
                CancellationToken::default(),
            )
            .await;
        let outcome = result.outcomes.into_iter().next().ok_or_else(|| {
            AppError::new(
                AppErrorKind::Protocol,
                "track_match_response_missing",
                "the other provider did not return a search outcome",
            )
            .with_provider(source)
        })?;
        if let Some(error) = outcome.error {
            return Err(error);
        }
        let Some(SearchResults::Tracks(page)) = outcome.results else {
            return Err(AppError::new(
                AppErrorKind::Protocol,
                "track_match_results_invalid",
                "the other provider returned an invalid track search response",
            )
            .with_provider(source));
        };
        let mut candidates = page
            .items
            .into_iter()
            .filter(|candidate| candidate.id.source == source)
            .filter(|candidate| !linked.contains(&candidate.id.to_string()))
            .filter_map(|candidate| {
                let (confidence, level) = score_tracks(&track, &candidate)?;
                Some(TrackMatchCandidate {
                    track: candidate,
                    confidence,
                    level,
                })
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|left, right| {
            right
                .confidence
                .total_cmp(&left.confidence)
                .then_with(|| left.track.id.to_string().cmp(&right.track.id.to_string()))
        });
        candidates.truncate(MAX_MATCH_CANDIDATES);
        Ok(TrackMatchResults { source, candidates })
    }

    pub async fn links(&self, id: SourceTrackId) -> Result<Vec<SourceTrackLink>, AppError> {
        self.run_store(move |store| store.list_for(&id)).await
    }

    pub async fn confirm(
        &self,
        track: Track,
        candidate: Track,
    ) -> Result<SourceTrackLink, AppError> {
        validate_track(&track)?;
        validate_track(&candidate)?;
        let (confidence, _) = score_tracks(&track, &candidate).ok_or_else(|| {
            AppError::new(
                AppErrorKind::InvalidInput,
                "track_match_confidence_too_low",
                "only medium or high confidence matches can be confirmed",
            )
        })?;
        self.run_store(move |store| store.confirm(&track.id, &candidate.id, confidence))
            .await
    }

    pub async fn remove(&self, left: SourceTrackId, right: SourceTrackId) -> Result<(), AppError> {
        self.run_store(move |store| store.remove(&left, &right))
            .await
    }

    async fn run_store<T>(
        &self,
        operation: impl FnOnce(SourceTrackLinkStore) -> Result<T, AppError> + Send + 'static,
    ) -> Result<T, AppError>
    where
        T: Send + 'static,
    {
        let store = self.store.clone();
        tauri::async_runtime::spawn_blocking(move || operation(store))
            .await
            .map_err(|_| AppError::internal("source track link storage task failed"))?
    }
}

fn validate_track(track: &Track) -> Result<(), AppError> {
    SourceTrackId::new(track.id.source, track.id.native_id.clone())
        .map_err(AppError::invalid_input)?;
    if track.title.trim().is_empty() || track.artists.is_empty() {
        return Err(AppError::invalid_input(
            "track matching requires a title and at least one artist",
        ));
    }
    Ok(())
}

fn other_source(source: MusicSource) -> MusicSource {
    match source {
        MusicSource::Netease => MusicSource::Qq,
        MusicSource::Qq => MusicSource::Netease,
    }
}

fn match_query(track: &Track) -> String {
    let mut query = track.title.trim().to_string();
    for artist in &track.artists {
        let candidate = format!("{query} {}", artist.name.trim());
        if candidate.chars().count() > 180 {
            break;
        }
        query = candidate;
    }
    query.chars().take(200).collect()
}

fn score_tracks(source: &Track, candidate: &Track) -> Option<(f32, MatchConfidence)> {
    if source.id.source == candidate.id.source || source.id == candidate.id {
        return None;
    }
    let source_title = title_parts(&source.title);
    let candidate_title = title_parts(&candidate.title);
    if source_title.version & PERFORMANCE_VERSION != candidate_title.version & PERFORMANCE_VERSION {
        return None;
    }
    let title = normalized_similarity(&source_title.base, &candidate_title.base);
    let artists = artist_similarity(source, candidate);
    let (duration, duration_compatible) = duration_similarity(source, candidate);
    if title < 0.74 || artists < 0.45 || !duration_compatible {
        return None;
    }
    let album = match (&source.album, &candidate.album) {
        (Some(left), Some(right)) => normalized_similarity(&left.name, &right.name),
        (None, None) => 0.5,
        _ => 0.4,
    };
    let version = if source_title.version == candidate_title.version {
        1.0
    } else {
        0.8
    };
    let confidence =
        title * 0.42 + artists * 0.30 + album * 0.10 + duration * 0.13 + version * 0.05;
    let level = if confidence >= HIGH_CONFIDENCE {
        MatchConfidence::High
    } else if confidence >= MEDIUM_CONFIDENCE {
        MatchConfidence::Medium
    } else {
        return None;
    };
    Some((confidence.clamp(0.0, 1.0), level))
}

fn artist_similarity(source: &Track, candidate: &Track) -> f32 {
    let left = source
        .artists
        .iter()
        .map(|artist| normalize(&artist.name))
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>();
    let right = candidate
        .artists
        .iter()
        .map(|artist| normalize(&artist.name))
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let source_coverage = left
        .iter()
        .map(|name| {
            right
                .iter()
                .map(|other| normalized_similarity(name, other))
                .fold(0.0_f32, f32::max)
        })
        .sum::<f32>()
        / left.len() as f32;
    let candidate_coverage = right
        .iter()
        .map(|name| {
            left.iter()
                .map(|other| normalized_similarity(name, other))
                .fold(0.0_f32, f32::max)
        })
        .sum::<f32>()
        / right.len() as f32;
    source_coverage * 0.7 + candidate_coverage * 0.3
}

fn duration_similarity(source: &Track, candidate: &Track) -> (f32, bool) {
    if source.duration_ms == 0 || candidate.duration_ms == 0 {
        return (0.5, true);
    }
    let difference = source.duration_ms.abs_diff(candidate.duration_ms);
    match difference {
        0..=2_000 => (1.0, true),
        2_001..=5_000 => (0.85, true),
        5_001..=10_000 => (0.65, true),
        10_001..=20_000 => (0.35, true),
        _ => (0.0, false),
    }
}

fn normalized_similarity(left: &str, right: &str) -> f32 {
    let left = normalize(left);
    let right = normalize(right);
    if left == right {
        return 1.0;
    }
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let left_bigrams = bigrams(&left);
    let right_bigrams = bigrams(&right);
    if left_bigrams.is_empty() || right_bigrams.is_empty() {
        return 0.0;
    }
    let intersection = left_bigrams.intersection(&right_bigrams).count() as f32;
    intersection * 2.0 / (left_bigrams.len() + right_bigrams.len()) as f32
}

fn bigrams(value: &str) -> BTreeSet<(char, char)> {
    let chars = value.chars().collect::<Vec<_>>();
    chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|character| character.is_alphanumeric())
        .collect()
}

const LIVE_VERSION: u8 = 1;
const COVER_VERSION: u8 = 1 << 1;
const REMIX_VERSION: u8 = 1 << 2;
const INSTRUMENTAL_VERSION: u8 = 1 << 3;
const ACOUSTIC_VERSION: u8 = 1 << 4;
const PERFORMANCE_VERSION: u8 =
    LIVE_VERSION | COVER_VERSION | REMIX_VERSION | INSTRUMENTAL_VERSION | ACOUSTIC_VERSION;
const REMASTER_VERSION: u8 = 1 << 5;
const EXPLICIT_VERSION: u8 = 1 << 6;

struct TitleParts {
    base: String,
    version: u8,
}

fn title_parts(value: &str) -> TitleParts {
    let lowercase = value.to_lowercase();
    let mut base = String::with_capacity(lowercase.len());
    let mut version = 0;
    let mut cursor = 0;
    while let Some((offset, opening)) = lowercase[cursor..]
        .char_indices()
        .find(|(_, character)| matches!(character, '(' | '[' | '（' | '【'))
    {
        let start = cursor + offset;
        base.push_str(&lowercase[cursor..start]);
        let closing = match opening {
            '(' | '（' => [')', '）'],
            _ => [']', '】'],
        };
        let content_start = start + opening.len_utf8();
        let closing_position = lowercase[content_start..]
            .char_indices()
            .find(|(_, character)| *character == closing[0] || *character == closing[1]);
        let Some((end_offset, closing)) = closing_position else {
            base.push_str(&lowercase[start..]);
            return TitleParts { base, version };
        };
        let end = content_start + end_offset;
        let annotation = &lowercase[content_start..end];
        let annotation_version = version_flags(annotation);
        if annotation_version == 0 && !is_version_annotation(annotation) {
            base.push_str(&lowercase[start..=end + closing.len_utf8() - 1]);
        } else {
            version |= annotation_version;
        }
        cursor = end + closing.len_utf8();
    }
    base.push_str(&lowercase[cursor..]);
    TitleParts { base, version }
}

fn is_version_annotation(value: &str) -> bool {
    value.contains("version") || value.contains("remaster") || value.contains('版')
}

fn version_flags(value: &str) -> u8 {
    let mut flags = 0;
    for (keywords, flag) in [
        (&["live", "现场"][..], LIVE_VERSION),
        (&["cover", "翻唱"][..], COVER_VERSION),
        (&["remix", "混音"][..], REMIX_VERSION),
        (&["instrumental", "伴奏"][..], INSTRUMENTAL_VERSION),
        (&["acoustic", "不插电"][..], ACOUSTIC_VERSION),
        (&["remaster", "重制"][..], REMASTER_VERSION),
        (&["explicit", "explicit版"][..], EXPLICIT_VERSION),
    ] {
        if keywords.iter().any(|keyword| value.contains(keyword)) {
            flags |= flag;
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::{
        domain::{
            model::{AlbumSummary, ArtistSummary, Availability},
            SourceId,
        },
        providers::{
            MusicProvider, Page, ProviderCapabilities, ProviderCapability, ProviderFuture,
            ProviderRegistry,
        },
    };

    use super::*;

    fn track(source: MusicSource, id: &str, title: &str, artist: &str) -> Track {
        Track {
            id: SourceTrackId::new(source, id).expect("track ID"),
            title: title.to_string(),
            artists: vec![ArtistSummary {
                id: SourceId::new(source, "artist").expect("artist ID"),
                name: artist.to_string(),
            }],
            album: Some(AlbumSummary {
                id: SourceId::new(source, "album").expect("album ID"),
                name: "Album".to_string(),
                cover_url: None,
            }),
            duration_ms: 180_000,
            qualities: Vec::new(),
            availability: Availability::Available,
            introduction: None,
        }
    }

    #[test]
    fn matching_compares_metadata_duration_and_performance_version() {
        let source = track(MusicSource::Netease, "123", "Song", "Artist");
        let exact = track(MusicSource::Qq, "mid", "Song", "Artist");
        let (confidence, level) = score_tracks(&source, &exact).expect("exact match");
        assert!(confidence >= HIGH_CONFIDENCE);
        assert_eq!(level, MatchConfidence::High);

        let mut medium = exact.clone();
        medium.album.as_mut().expect("album").name = "XYZ".to_string();
        medium.duration_ms += 8_000;
        let (_, level) = score_tracks(&source, &medium).expect("medium match");
        assert_eq!(level, MatchConfidence::Medium);

        let wrong_artist = track(MusicSource::Qq, "other", "Song", "Someone Else");
        assert!(score_tracks(&source, &wrong_artist).is_none());
        let live = track(MusicSource::Qq, "live", "Song (Live)", "Artist");
        assert!(score_tracks(&source, &live).is_none());
        let mut wrong_duration = exact;
        wrong_duration.duration_ms += 30_000;
        assert!(score_tracks(&source, &wrong_duration).is_none());
    }

    #[test]
    fn equivalent_version_annotations_do_not_create_false_conflicts() {
        let source = track(MusicSource::Netease, "123", "Song（现场版）", "Artist");
        let candidate = track(MusicSource::Qq, "mid", "Song [Live]", "Artist");
        assert!(score_tracks(&source, &candidate).is_some());
    }

    struct StubProvider {
        source: MusicSource,
        tracks: Vec<Track>,
        searches: AtomicU64,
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
                self.searches.fetch_add(1, Ordering::SeqCst);
                Ok(SearchResults::Tracks(Page::new(
                    self.tracks.clone(),
                    PageRequest::default(),
                    Some(self.tracks.len() as u64),
                )))
            })
        }
    }

    #[test]
    fn search_is_limited_and_confirmation_is_never_automatic() {
        let source = track(MusicSource::Netease, "123", "Song", "Artist");
        let exact = track(MusicSource::Qq, "mid", "Song", "Artist");
        let wrong = track(MusicSource::Qq, "wrong", "Song", "Someone Else");
        let netease = Arc::new(StubProvider {
            source: MusicSource::Netease,
            tracks: Vec::new(),
            searches: AtomicU64::new(0),
        });
        let qq = Arc::new(StubProvider {
            source: MusicSource::Qq,
            tracks: vec![exact, wrong],
            searches: AtomicU64::new(0),
        });
        let mut registry = ProviderRegistry::default();
        registry.register_arc(netease.clone()).expect("Netease");
        registry.register_arc(qq.clone()).expect("QQ");
        let catalog = Arc::new(CatalogService::from_registry(registry, None));
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let service = TrackMatchService::new(catalog, database);

        let results =
            tauri::async_runtime::block_on(service.find(source.clone())).expect("find candidates");
        assert_eq!(results.source, MusicSource::Qq);
        assert_eq!(results.candidates.len(), 1);
        assert_eq!(netease.searches.load(Ordering::SeqCst), 0);
        assert_eq!(qq.searches.load(Ordering::SeqCst), 1);
        assert!(
            tauri::async_runtime::block_on(service.links(source.id.clone()))
                .expect("links remain empty")
                .is_empty()
        );

        let candidate = results.candidates[0].track.clone();
        tauri::async_runtime::block_on(service.confirm(source.clone(), candidate))
            .expect("confirm candidate");
        assert_eq!(
            tauri::async_runtime::block_on(service.links(source.id.clone()))
                .expect("saved link")
                .len(),
            1
        );
        let results = tauri::async_runtime::block_on(service.find(source)).expect("find again");
        assert!(results.candidates.is_empty());
    }
}
