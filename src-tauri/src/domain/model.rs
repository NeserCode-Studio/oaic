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
pub struct LyricLine {
    pub position_ms: Option<u64>,
    pub text: String,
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
