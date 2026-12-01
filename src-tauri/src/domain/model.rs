use serde::{Deserialize, Serialize};

use super::ids::{SourceId, SourceTrackId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSummary {
    pub id: SourceId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummary {
    pub id: SourceId,
    pub name: String,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Unknown,
    Available,
    VipOnly,
    RegionBlocked,
    CopyrightBlocked,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityLevel {
    Standard,
    High,
    Lossless,
    HiRes,
    Spatial,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioQuality {
    pub level: QualityLevel,
    pub format: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: SourceTrackId,
    pub title: String,
    pub artists: Vec<ArtistSummary>,
    pub album: Option<AlbumSummary>,
    pub duration_ms: u64,
    pub qualities: Vec<AudioQuality>,
    pub availability: Availability,
    #[serde(default)]
    pub introduction: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub id: SourceId,
    pub name: String,
    pub avatar_url: Option<String>,
    pub biography: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: SourceId,
    pub name: String,
    pub cover_url: Option<String>,
    pub release_date: Option<String>,
    pub track_count: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalCollectionKind {
    Album,
    Artist,
}

impl LocalCollectionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Artist => "artist",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocalCollectionItem {
    Album { album: Album },
    Artist { artist: Artist },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocalCollectionFavorite {
    Album {
        album: Album,
        favorited_at_ms: u64,
    },
    Artist {
        artist: Artist,
        favorited_at_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistKind {
    Public,
    Owned,
    Subscribed,
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: SourceId,
    pub name: String,
    pub cover_url: Option<String>,
    pub owner_name: Option<String>,
    pub track_count: Option<u32>,
    pub kind: PlaylistKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPlaylist {
    pub id: String,
    pub name: String,
    pub track_count: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedLocalPlaylist {
    pub name: String,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryExport {
    pub version: u32,
    pub generated_at_ms: u64,
    pub playlists: Vec<ExportedLocalPlaylist>,
    pub source_links: Vec<SourceTrackLink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryImportSummary {
    pub playlists: usize,
    pub tracks: usize,
    pub source_links: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    pub id: SourceId,
    pub nickname: String,
    pub avatar_url: Option<String>,
    pub signature: Option<String>,
    pub level: Option<u32>,
    pub listen_songs: Option<u32>,
    pub following_count: Option<u32>,
    pub follower_count: Option<u32>,
    pub playlist_count: Option<u32>,
    pub vip_type: Option<i64>,
    pub vip_level: Option<u32>,
    pub vip_experience: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayHistoryEntry {
    pub track: Track,
    pub play_count: u32,
    pub played_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadJob {
    pub id: u64,
    pub track: Track,
    pub requested_quality: QualityLevel,
    pub directory: String,
    pub state: DownloadState,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub quality: Option<AudioQuality>,
    pub file_name: Option<String>,
    pub error: Option<super::AppError>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSettings {
    pub directory: String,
    pub available_bytes: u64,
    pub speed_limit_bytes_per_second: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot<T> {
    pub data: T,
    pub synced_at_ms: u64,
    pub stale: bool,
    pub warning: Option<super::AppError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricLinkKind {
    Artist,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLink {
    pub kind: LyricLinkKind,
    pub id: SourceId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricSegment {
    pub text: String,
    pub link: Option<LyricLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub text: String,
    pub words: Vec<LyricWord>,
    #[serde(default)]
    pub segments: Vec<LyricSegment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    pub track_id: SourceTrackId,
    pub original: Vec<LyricLine>,
    pub translation: Vec<LyricLine>,
    pub romanization: Vec<LyricLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueItemState {
    Pending,
    Loading,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub queue_id: u64,
    pub track: Track,
    pub added_at_ms: u64,
    pub state: QueueItemState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackMode {
    Sequential,
    Loop,
    RepeatOne,
    Shuffle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    pub revision: u64,
    pub items: Vec<QueueItem>,
    pub current_index: Option<usize>,
    pub position_ms: u64,
    pub mode: PlaybackMode,
    pub next_queue_id: u64,
}

impl Default for QueueSnapshot {
    fn default() -> Self {
        Self {
            revision: 0,
            items: Vec::new(),
            current_index: None,
            position_ms: 0,
            mode: PlaybackMode::Sequential,
            next_queue_id: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMethod {
    ProviderMapping,
    Metadata,
    Duration,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceTrackLink {
    pub left: SourceTrackId,
    pub right: SourceTrackId,
    pub method: MatchMethod,
    pub confidence: f32,
    pub user_confirmed: bool,
    pub created_at_ms: u64,
}

impl SourceTrackLink {
    pub fn new(
        left: SourceTrackId,
        right: SourceTrackId,
        method: MatchMethod,
        confidence: f32,
        user_confirmed: bool,
        created_at_ms: u64,
    ) -> Result<Self, String> {
        if left.source == right.source
            || !confidence.is_finite()
            || !(0.0..=1.0).contains(&confidence)
        {
            return Err(
                "a source link requires different sources and confidence between 0 and 1"
                    .to_string(),
            );
        }
        Ok(Self {
            left,
            right,
            method,
            confidence,
            user_confirmed,
            created_at_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ids::MusicSource;

    #[test]
    fn source_links_are_explicit_and_cross_source() {
        let left = SourceTrackId::new(MusicSource::Netease, "123").expect("Netease ID");
        let right = SourceTrackId::new(MusicSource::Qq, "songmid").expect("QQ ID");
        let link = SourceTrackLink::new(
            left.clone(),
            right.clone(),
            MatchMethod::Manual,
            1.0,
            true,
            1_000,
        )
        .expect("valid link");
        assert!(link.user_confirmed);
        assert!(SourceTrackLink::new(
            left.clone(),
            left.clone(),
            MatchMethod::Metadata,
            0.8,
            false,
            1_000,
        )
        .is_err());
        assert!(
            SourceTrackLink::new(left, right, MatchMethod::Duration, f32::NAN, false, 1_000)
                .is_err()
        );
    }
}
