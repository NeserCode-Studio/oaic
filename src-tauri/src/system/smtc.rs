use std::sync::Mutex;
#[cfg(windows)]
use std::time::{Duration, Instant};

use crate::domain::{
    events::{EventVersion, PlaybackState},
    model::{QueueSnapshot, Track},
    MusicSource,
};
use crate::playback::PlaybackSnapshot;
#[cfg(windows)]
use crate::{
    diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger},
    domain::AppError,
    playback::PlaybackEngine,
    providers::CatalogService,
};
#[cfg(windows)]
use tauri::AppHandle;
#[cfg(windows)]
use windows::{
    core::{factory, Result, HSTRING},
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsDisplayUpdater, SystemMediaTransportControlsTimelineProperties,
    },
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    Win32::{Foundation::HWND, System::WinRT::ISystemMediaTransportControlsInterop},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtcPlaybackStatus {
    Closed,
    Changing,
    Playing,
    Paused,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtcMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover: Option<SmtcCover>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtcCover {
    pub source: MusicSource,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtcCommand {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEngineAction {
    Resume,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtcUpdate {
    pub state_version: u64,
    pub status: SmtcPlaybackStatus,
    pub metadata: SmtcMetadata,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Debug, Default)]
pub struct SmtcUpdateGate {
    version: Mutex<EventVersion>,
}

#[derive(Debug, Default)]
struct CoverSelection {
    desired: Option<SmtcCover>,
    loading: Option<SmtcCover>,
    loaded: Option<SmtcCover>,
    failed: Option<SmtcCover>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CoverAction {
    Unchanged,
    Clear,
    Load(SmtcCover),
}

#[cfg(windows)]
const TIMELINE_UPDATE_INTERVAL: Duration = Duration::from_secs(1);

#[cfg(windows)]
struct CoverThumbnail {
    reference: RandomAccessStreamReference,
    _stream: InMemoryRandomAccessStream,
}

#[cfg(windows)]
pub struct SmtcController {
    controls: SystemMediaTransportControls,
    updater: SystemMediaTransportControlsDisplayUpdater,
    app: AppHandle,
    catalog: std::sync::Arc<CatalogService>,
    logger: std::sync::Arc<RuntimeLogger>,
    gate: Mutex<SmtcUpdateGate>,
    last_timeline_update: Mutex<Option<Instant>>,
    cover_selection: Mutex<CoverSelection>,
    thumbnail: Mutex<Option<CoverThumbnail>>,
}

#[cfg(windows)]
impl SmtcController {
    pub fn new(
        hwnd: HWND,
        engine: std::sync::Weak<PlaybackEngine>,
        logger: std::sync::Arc<RuntimeLogger>,
        catalog: std::sync::Arc<CatalogService>,
        app: AppHandle,
    ) -> Result<Self> {
        let interop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd) }?;
        controls.SetIsEnabled(true)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(false)?;
        controls.SetIsRecordEnabled(false)?;
        controls.SetIsFastForwardEnabled(false)?;
        controls.SetIsRewindEnabled(false)?;
        controls.SetIsChannelUpEnabled(false)?;
        controls.SetIsChannelDownEnabled(false)?;

        let button_engine = engine;
        let button_logger = std::sync::Arc::clone(&logger);
        let handler = TypedEventHandler::new(
            move |_sender: windows::core::Ref<'_, SystemMediaTransportControls>,
                  args: windows::core::Ref<
                '_,
                SystemMediaTransportControlsButtonPressedEventArgs,
            >|
                  -> Result<()> {
                let button = args.ok()?.Button()?;
                let Some(engine) = button_engine.upgrade() else {
                    return Ok(());
                };
                let result = match button {
                    SystemMediaTransportControlsButton::Play => engine.resume().map(|_| ()),
                    SystemMediaTransportControlsButton::Pause => engine.pause().map(|_| ()),
                    SystemMediaTransportControlsButton::Next => engine
                        .next(crate::domain::model::QualityLevel::Lossless)
                        .map(|_| ()),
                    SystemMediaTransportControlsButton::Previous => engine
                        .previous(crate::domain::model::QualityLevel::Lossless)
                        .map(|_| ()),
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    let _ = button_logger.record(LogRecord::new(
                        LogLevel::Warn,
                        "system.smtc",
                        format!("system media command failed: {}", error.code),
                    ));
                }
                Ok(())
            },
        );
        controls.ButtonPressed(&handler)?;

        let updater = controls.DisplayUpdater()?;
        updater.SetType(MediaPlaybackType::Music)?;
        updater.Update()?;

        Ok(Self {
            controls,
            updater,
            app,
            catalog,
            logger,
            gate: Mutex::new(SmtcUpdateGate::default()),
            last_timeline_update: Mutex::new(None),
            cover_selection: Mutex::new(CoverSelection::default()),
            thumbnail: Mutex::new(None),
        })
    }

    pub fn update(
        self: &std::sync::Arc<Self>,
        playback: &PlaybackSnapshot,
        queue: &QueueSnapshot,
        immediate: bool,
    ) -> Result<()> {
        if !immediate && !self.should_update_timeline() {
            return Ok(());
        }
        let Some(update) = self
            .gate
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .build(playback, queue)
        else {
            return Ok(());
        };

        if let Err(error) = self.apply_update(&update) {
            let _ = self.logger.record(LogRecord::new(
                LogLevel::Warn,
                "system.smtc",
                format!("system media update failed: {error}"),
            ));
            return Err(error);
        }
        Ok(())
    }

    fn apply_update(self: &std::sync::Arc<Self>, update: &SmtcUpdate) -> Result<()> {
        self.controls
            .SetPlaybackStatus(media_status(update.status))?;
        self.controls.SetIsPlayEnabled(update.can_play)?;
        self.controls.SetIsPauseEnabled(update.can_pause)?;
        self.controls.SetIsNextEnabled(update.can_next)?;
        self.controls.SetIsPreviousEnabled(update.can_previous)?;

        let music = self.updater.MusicProperties()?;
        music.SetTitle(&hstring(update.metadata.title.as_deref()))?;
        music.SetArtist(&hstring(update.metadata.artist.as_deref()))?;
        music.SetAlbumTitle(&hstring(update.metadata.album.as_deref()))?;
        self.updater.Update()?;
        self.sync_cover(update.metadata.cover.clone());

        let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
        timeline.SetStartTime(time_span(0))?;
        timeline.SetMinSeekTime(time_span(0))?;
        timeline.SetPosition(time_span(update.position_ms))?;
        timeline.SetMaxSeekTime(time_span(update.duration_ms))?;
        timeline.SetEndTime(time_span(update.duration_ms))?;
        self.controls.UpdateTimelineProperties(&timeline)?;
        Ok(())
    }

    fn should_update_timeline(&self) -> bool {
        let mut last = self
            .last_timeline_update
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match *last {
            Some(last) if last.elapsed() < TIMELINE_UPDATE_INTERVAL => false,
            _ => {
                *last = Some(Instant::now());
                true
            }
        }
    }

    fn sync_cover(self: &std::sync::Arc<Self>, cover: Option<SmtcCover>) {
        let action = self
            .cover_selection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .select(cover);
        match action {
            CoverAction::Unchanged => {}
            CoverAction::Clear => self.clear_thumbnail(),
            CoverAction::Load(cover) => {
                self.clear_thumbnail();
                self.load_cover(cover);
            }
        }
    }

    fn clear_thumbnail(&self) {
        let result = self
            .updater
            .SetThumbnail(None::<&RandomAccessStreamReference>)
            .and_then(|_| self.updater.Update());
        *self
            .thumbnail
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        if let Err(error) = result {
            self.log_cover_warning(format!("system media thumbnail clear failed: {error}"));
        }
    }

    fn load_cover(self: &std::sync::Arc<Self>, cover: SmtcCover) {
        let controller = std::sync::Arc::downgrade(self);
        let catalog = std::sync::Arc::clone(&self.catalog);
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            let result = catalog.cover_bytes(cover.source, cover.url.clone()).await;
            let Some(controller) = controller.upgrade() else {
                return;
            };
            let _ = app.run_on_main_thread(move || {
                controller.apply_cover_result(&cover, result);
            });
        });
    }

    fn apply_cover_result(
        &self,
        cover: &SmtcCover,
        result: std::result::Result<Vec<u8>, AppError>,
    ) {
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error) => {
                if self.complete_cover(cover, false) {
                    self.log_cover_warning(format!(
                        "system media cover request failed: {}",
                        error.code
                    ));
                }
                return;
            }
        };
        let thumbnail = match thumbnail_from_bytes(&bytes) {
            Ok(thumbnail) => thumbnail,
            Err(error) => {
                if self.complete_cover(cover, false) {
                    self.log_cover_warning(format!(
                        "system media cover stream creation failed: {error}"
                    ));
                }
                return;
            }
        };
        if !self.complete_cover(cover, true) {
            return;
        }
        if let Err(error) = self
            .updater
            .SetThumbnail(&thumbnail.reference)
            .and_then(|_| self.updater.Update())
        {
            self.reject_loaded_cover(cover);
            self.log_cover_warning(format!("system media thumbnail update failed: {error}"));
            return;
        }
        *self
            .thumbnail
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(thumbnail);
    }

    fn complete_cover(&self, cover: &SmtcCover, success: bool) -> bool {
        self.cover_selection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .complete(cover, success)
    }

    fn reject_loaded_cover(&self, cover: &SmtcCover) {
        self.cover_selection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .reject_loaded(cover);
    }

    fn log_cover_warning(&self, message: String) {
        let _ = self
            .logger
            .record(LogRecord::new(LogLevel::Warn, "system.smtc", message));
    }
}

#[cfg(windows)]
fn thumbnail_from_bytes(bytes: &[u8]) -> Result<CoverThumbnail> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.get()?;
    writer.FlushAsync()?.get()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let reference = RandomAccessStreamReference::CreateFromStream(&stream)?;
    Ok(CoverThumbnail {
        reference,
        _stream: stream,
    })
}

impl CoverSelection {
    fn select(&mut self, cover: Option<SmtcCover>) -> CoverAction {
        if self.desired == cover {
            let Some(cover) = cover else {
                return CoverAction::Unchanged;
            };
            if self.loaded.as_ref() == Some(&cover)
                || self.loading.as_ref() == Some(&cover)
                || self.failed.as_ref() == Some(&cover)
            {
                return CoverAction::Unchanged;
            }
            self.loading = Some(cover.clone());
            return CoverAction::Load(cover);
        }

        self.desired = cover.clone();
        self.loading = cover.clone();
        self.loaded = None;
        self.failed = None;
        match cover {
            Some(cover) => CoverAction::Load(cover),
            None => CoverAction::Clear,
        }
    }

    fn complete(&mut self, cover: &SmtcCover, success: bool) -> bool {
        if self.desired.as_ref() != Some(cover) || self.loading.as_ref() != Some(cover) {
            return false;
        }
        self.loading = None;
        if success {
            self.loaded = Some(cover.clone());
            self.failed = None;
        } else {
            self.failed = Some(cover.clone());
        }
        true
    }

    fn reject_loaded(&mut self, cover: &SmtcCover) {
        if self.desired.as_ref() == Some(cover) {
            self.loaded = None;
            self.failed = Some(cover.clone());
        }
    }
}

impl SmtcUpdateGate {
    pub fn build(&self, playback: &PlaybackSnapshot, queue: &QueueSnapshot) -> Option<SmtcUpdate> {
        let mut version = self
            .version
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !version.accept(playback.version) {
            return None;
        }
        let current = queue
            .current_index
            .and_then(|index| queue.items.get(index))
            .map(|item| &item.track);
        let has_multiple_tracks = queue.items.len() > 1;
        Some(SmtcUpdate {
            state_version: playback.state_version,
            status: smtc_status(playback.state),
            metadata: metadata(current),
            position_ms: playback.position_ms,
            duration_ms: playback.duration_ms,
            can_play: playback.state == PlaybackState::Paused,
            can_pause: playback.state == PlaybackState::Playing,
            can_next: has_multiple_tracks,
            can_previous: has_multiple_tracks,
        })
    }
}

pub fn smtc_status(state: PlaybackState) -> SmtcPlaybackStatus {
    match state {
        PlaybackState::Playing => SmtcPlaybackStatus::Playing,
        PlaybackState::Paused => SmtcPlaybackStatus::Paused,
        PlaybackState::Resolving | PlaybackState::Buffering => SmtcPlaybackStatus::Changing,
        PlaybackState::Idle
        | PlaybackState::Stopping
        | PlaybackState::Ended
        | PlaybackState::Error => SmtcPlaybackStatus::Stopped,
    }
}

pub fn metadata(track: Option<&Track>) -> SmtcMetadata {
    let Some(track) = track else {
        return SmtcMetadata {
            title: None,
            artist: None,
            album: None,
            cover: None,
        };
    };
    let artist = if track.artists.is_empty() {
        None
    } else {
        Some(
            track
                .artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect::<Vec<_>>()
                .join(" / "),
        )
    };
    SmtcMetadata {
        title: Some(track.title.clone()),
        artist,
        album: track.album.as_ref().map(|album| album.name.clone()),
        cover: track
            .album
            .as_ref()
            .and_then(|album| album.cover_url.clone())
            .map(|url| SmtcCover {
                source: track.id.source,
                url,
            }),
    }
}

pub fn engine_action(command: SmtcCommand) -> PlaybackEngineAction {
    match command {
        SmtcCommand::Play => PlaybackEngineAction::Resume,
        SmtcCommand::Pause => PlaybackEngineAction::Pause,
        SmtcCommand::Next => PlaybackEngineAction::Next,
        SmtcCommand::Previous => PlaybackEngineAction::Previous,
    }
}

#[cfg(windows)]
fn media_status(status: SmtcPlaybackStatus) -> MediaPlaybackStatus {
    match status {
        SmtcPlaybackStatus::Closed => MediaPlaybackStatus::Closed,
        SmtcPlaybackStatus::Changing => MediaPlaybackStatus::Changing,
        SmtcPlaybackStatus::Playing => MediaPlaybackStatus::Playing,
        SmtcPlaybackStatus::Paused => MediaPlaybackStatus::Paused,
        SmtcPlaybackStatus::Stopped => MediaPlaybackStatus::Stopped,
    }
}

#[cfg(windows)]
fn hstring(value: Option<&str>) -> HSTRING {
    HSTRING::from(value.unwrap_or_default())
}

#[cfg(windows)]
fn time_span(milliseconds: u64) -> TimeSpan {
    const TICKS_PER_MILLISECOND: u64 = 10_000;
    let maximum_milliseconds = (i64::MAX / TICKS_PER_MILLISECOND as i64) as u64;
    if milliseconds > maximum_milliseconds {
        TimeSpan { Duration: i64::MAX }
    } else {
        TimeSpan {
            Duration: (milliseconds * TICKS_PER_MILLISECOND) as i64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        model::{AlbumSummary, ArtistSummary, Availability},
        MusicSource, SourceId, SourceTrackId,
    };

    fn track(id: &str) -> Track {
        Track {
            id: SourceTrackId::new(MusicSource::Netease, id).expect("track ID"),
            title: format!("Track {id}"),
            artists: vec![ArtistSummary {
                id: SourceId::new(MusicSource::Netease, "artist").expect("artist ID"),
                name: "Artist".to_string(),
            }],
            album: Some(AlbumSummary {
                id: SourceId::new(MusicSource::Netease, "album").expect("album ID"),
                name: "Album".to_string(),
                cover_url: None,
            }),
            duration_ms: 10_000,
            qualities: Vec::new(),
            availability: Availability::Available,
            introduction: None,
        }
    }

    fn playback(version: u64, state: PlaybackState) -> PlaybackSnapshot {
        PlaybackSnapshot {
            version,
            state_version: version,
            command_version: version,
            state,
            track: Some(SourceTrackId::new(MusicSource::Netease, "1").expect("track ID")),
            error: None,
            position_ms: 1_000,
            duration_ms: 10_000,
        }
    }

    fn queue(tracks: Vec<Track>) -> QueueSnapshot {
        QueueSnapshot {
            revision: 1,
            items: tracks
                .into_iter()
                .map(|track| crate::domain::model::QueueItem {
                    queue_id: track.id.native_id.parse().expect("queue ID"),
                    track,
                    added_at_ms: 0,
                    state: crate::domain::model::QueueItemState::Ready,
                })
                .collect(),
            current_index: Some(0),
            position_ms: 1_000,
            mode: crate::domain::model::PlaybackMode::Sequential,
            next_queue_id: 3,
        }
    }

    #[test]
    fn builds_metadata_buttons_and_timeline_from_authoritative_state() {
        let gate = SmtcUpdateGate::default();
        let update = gate
            .build(
                &playback(2, PlaybackState::Playing),
                &queue(vec![track("1"), track("2")]),
            )
            .expect("first update");

        assert_eq!(update.state_version, 2);
        assert_eq!(update.status, SmtcPlaybackStatus::Playing);
        assert_eq!(
            update.metadata,
            SmtcMetadata {
                title: Some("Track 1".to_string()),
                artist: Some("Artist".to_string()),
                album: Some("Album".to_string()),
                cover: None,
            }
        );
        assert_eq!(update.position_ms, 1_000);
        assert_eq!(update.duration_ms, 10_000);
        assert!(!update.can_play);
        assert!(update.can_pause);
        assert!(update.can_next);
        assert!(update.can_previous);
    }

    #[test]
    fn maps_every_playback_state_and_leaves_missing_metadata_empty() {
        let cases = [
            (PlaybackState::Idle, SmtcPlaybackStatus::Stopped),
            (PlaybackState::Resolving, SmtcPlaybackStatus::Changing),
            (PlaybackState::Buffering, SmtcPlaybackStatus::Changing),
            (PlaybackState::Playing, SmtcPlaybackStatus::Playing),
            (PlaybackState::Paused, SmtcPlaybackStatus::Paused),
            (PlaybackState::Stopping, SmtcPlaybackStatus::Stopped),
            (PlaybackState::Ended, SmtcPlaybackStatus::Stopped),
            (PlaybackState::Error, SmtcPlaybackStatus::Stopped),
        ];
        for (state, expected) in cases {
            assert_eq!(smtc_status(state), expected);
        }
        assert_eq!(
            metadata(None),
            SmtcMetadata {
                title: None,
                artist: None,
                album: None,
                cover: None,
            }
        );
    }

    #[test]
    fn cover_metadata_keeps_the_provider_scope_for_the_shared_cover_cache() {
        let mut track = track("1");
        track.album.as_mut().expect("album").cover_url =
            Some("https://p1.music.126.net/cover.jpg".to_string());

        assert_eq!(
            metadata(Some(&track)).cover,
            Some(SmtcCover {
                source: MusicSource::Netease,
                url: "https://p1.music.126.net/cover.jpg".to_string(),
            })
        );
    }

    fn cover(id: &str) -> SmtcCover {
        SmtcCover {
            source: MusicSource::Netease,
            url: format!("https://p1.music.126.net/{id}.jpg"),
        }
    }

    #[test]
    fn late_cover_results_cannot_replace_the_current_track() {
        let first = cover("first");
        let second = cover("second");
        let mut selection = CoverSelection::default();

        assert_eq!(
            selection.select(Some(first.clone())),
            CoverAction::Load(first.clone())
        );
        assert_eq!(
            selection.select(Some(second.clone())),
            CoverAction::Load(second.clone())
        );
        assert!(!selection.complete(&first, true));
        assert_eq!(selection.loaded, None);
        assert!(selection.complete(&second, true));
        assert_eq!(selection.loaded, Some(second));
    }

    #[test]
    fn a_cover_is_not_requested_twice_while_loading_or_after_failure() {
        let same_cover = cover("same");
        let mut selection = CoverSelection::default();

        assert_eq!(
            selection.select(Some(same_cover.clone())),
            CoverAction::Load(same_cover.clone())
        );
        assert_eq!(
            selection.select(Some(same_cover.clone())),
            CoverAction::Unchanged
        );
        assert!(selection.complete(&same_cover, false));
        assert_eq!(
            selection.select(Some(same_cover.clone())),
            CoverAction::Unchanged
        );
        assert!(!selection.complete(&same_cover, true));

        let successful = cover("successful");
        assert_eq!(
            selection.select(Some(successful.clone())),
            CoverAction::Load(successful.clone())
        );
        assert!(selection.complete(&successful, true));
        assert_eq!(selection.select(Some(successful)), CoverAction::Unchanged);
    }

    #[test]
    fn changing_or_clearing_the_track_resets_cover_state() {
        let first = cover("first");
        let second = cover("second");
        let mut selection = CoverSelection::default();

        assert_eq!(
            selection.select(Some(first.clone())),
            CoverAction::Load(first.clone())
        );
        assert!(selection.complete(&first, true));
        assert_eq!(
            selection.select(Some(second)),
            CoverAction::Load(cover("second"))
        );
        assert_eq!(selection.select(None), CoverAction::Clear);
        assert_eq!(selection.desired, None);
        assert_eq!(selection.loaded, None);
        assert_eq!(selection.loading, None);
    }

    #[test]
    fn stale_versions_do_not_publish_updates() {
        let gate = SmtcUpdateGate::default();
        assert!(gate
            .build(
                &playback(3, PlaybackState::Playing),
                &queue(vec![track("1")])
            )
            .is_some());
        assert!(gate
            .build(
                &playback(2, PlaybackState::Paused),
                &queue(vec![track("1")])
            )
            .is_none());
        assert!(gate
            .build(
                &playback(3, PlaybackState::Paused),
                &queue(vec![track("1")])
            )
            .is_none());
        let update = gate
            .build(
                &playback(4, PlaybackState::Paused),
                &queue(vec![track("1")]),
            )
            .expect("newer update");
        assert!(update.can_play);
        assert!(!update.can_pause);
        assert!(!update.can_next);
        assert!(!update.can_previous);
    }

    #[test]
    fn system_commands_map_to_engine_actions() {
        assert_eq!(
            engine_action(SmtcCommand::Play),
            PlaybackEngineAction::Resume
        );
        assert_eq!(
            engine_action(SmtcCommand::Pause),
            PlaybackEngineAction::Pause
        );
        assert_eq!(engine_action(SmtcCommand::Next), PlaybackEngineAction::Next);
        assert_eq!(
            engine_action(SmtcCommand::Previous),
            PlaybackEngineAction::Previous
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_timeline_uses_milliseconds_and_saturates_overflow() {
        assert_eq!(time_span(0).Duration, 0);
        assert_eq!(time_span(1).Duration, 10_000);
        assert_eq!(time_span(1_234).Duration, 12_340_000);
        assert_eq!(time_span(u64::MAX).Duration, i64::MAX);
    }
}
