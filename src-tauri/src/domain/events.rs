use serde::{Deserialize, Serialize};

use super::{
    errors::AppError,
    ids::{MusicSource, SourceTrackId},
};

pub const PLAYBACK_STATE_EVENT: &str = "playback://state";
pub const PLAYBACK_PROGRESS_EVENT: &str = "playback://progress";
pub const PLAYBACK_SPECTRUM_EVENT: &str = "playback://spectrum";
pub const QUEUE_CHANGED_EVENT: &str = "queue://changed";
pub const PROVIDER_STATUS_EVENT: &str = "provider://status";
pub const ACCOUNT_STATUS_EVENT: &str = "account://status";
pub const DOWNLOAD_PROGRESS_EVENT: &str = "download://progress";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionedEvent<T> {
    pub version: u64,
    pub payload: T,
}

#[derive(Debug, Default)]
pub struct EventVersion {
    current: u64,
}

impl EventVersion {
    pub fn accept(&mut self, version: u64) -> bool {
        if version <= self.current {
            return false;
        }
        self.current = version;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    Idle,
    Resolving,
    Buffering,
    Playing,
    Paused,
    Stopping,
    Ended,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStateEvent {
    pub state: PlaybackState,
    pub track: Option<SourceTrackId>,
    pub error: Option<AppError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackProgressEvent {
    pub state_version: u64,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub buffered_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSpectrumEvent {
    pub state_version: u64,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueChangedEvent {
    pub revision: u64,
    pub current_index: Option<usize>,
    pub item_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatusEvent {
    pub provider: MusicSource,
    pub available: bool,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountConnectionState {
    LoggedOut,
    Stored,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatusEvent {
    pub provider: MusicSource,
    pub state: AccountConnectionState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_event_versions_are_ignored() {
        let mut version = EventVersion::default();
        assert!(version.accept(1));
        assert!(version.accept(3));
        assert!(!version.accept(3));
        assert!(!version.accept(2));
        assert!(version.accept(4));
    }

    #[test]
    fn progress_uses_the_documented_frontend_field_names() {
        let event = VersionedEvent {
            version: 7,
            payload: PlaybackProgressEvent {
                state_version: 7,
                position_ms: 1_000,
                duration_ms: 10_000,
                buffered_ms: 3_000,
            },
        };
        let value = serde_json::to_value(event).expect("serialize progress");
        assert_eq!(value["version"], 7);
        assert_eq!(value["payload"]["stateVersion"], 7);
        assert_eq!(value["payload"]["positionMs"], 1_000);
    }

    #[test]
    fn spectrum_uses_the_documented_frontend_field_names() {
        let event = PlaybackSpectrumEvent {
            state_version: 9,
            bass: 0.1,
            mid: 0.2,
            treble: 0.3,
        };
        let value = serde_json::to_value(event).expect("serialize spectrum");
        assert_eq!(value["stateVersion"], 9);
        assert!((value["bass"].as_f64().expect("bass") - 0.1).abs() < 0.000_001);
        assert!((value["mid"].as_f64().expect("mid") - 0.2).abs() < 0.000_001);
        assert!((value["treble"].as_f64().expect("treble") - 0.3).abs() < 0.000_001);
    }
}
