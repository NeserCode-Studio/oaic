use std::{
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    domain::{
        events::{PlaybackProgressEvent, PlaybackState, PlaybackStateEvent, VersionedEvent},
        model::{PlaybackMode, QualityLevel, QueueItem, QueueSnapshot, Track},
        AppError, AppErrorKind, SourceTrackId,
    },
    providers::{
        async_util::sleep_until, media_fetch::MediaFetchService, CancellationToken,
        MediaResolutionService,
    },
    storage::{CacheStats, Database, PlaybackQueueStore, DEFAULT_CACHE_CAPACITY_BYTES},
};

use super::{
    load_media, AudioCache, AudioDecoder, AudioInfo, AudioOutput, LoadedSource, MediaPrefetcher,
    NextTrackPrefetch, PcmChunk, PcmOutputSender, PlaybackQueue, QueueEventSink, QueueRemoval,
};

const CONTROL_POLL_INTERVAL: Duration = Duration::from_millis(5);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub type PlaybackEventSink = Arc<dyn Fn(VersionedEvent<PlaybackStateEvent>) + Send + Sync>;
pub type PlaybackProgressSink = Arc<dyn Fn(VersionedEvent<PlaybackProgressEvent>) + Send + Sync>;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub version: u64,
    pub state_version: u64,
    pub command_version: u64,
    pub state: PlaybackState,
    pub track: Option<SourceTrackId>,
    pub error: Option<AppError>,
    pub position_ms: u64,
    pub duration_ms: u64,
}

pub struct PlaybackEngine {
    state: Arc<StateStore>,
    backend: Arc<dyn PlaybackBackend>,
    queue: Arc<PlaybackQueue>,
    prefetch: Option<Arc<dyn NextTrackPrefetch>>,
    queue_control: Mutex<()>,
    active: Mutex<Option<ActivePlayback>>,
    next_command: AtomicU64,
    volume: Arc<AtomicU32>,
    audio_cache: Option<Arc<AudioCache>>,
}

impl PlaybackEngine {
    pub fn new(
        resolver: Arc<MediaResolutionService>,
        fetcher: Arc<MediaFetchService>,
        database: Arc<Database>,
    ) -> Result<Self, AppError> {
        let cache = Arc::new(AudioCache::open(
            fetcher.root(),
            DEFAULT_CACHE_CAPACITY_BYTES,
        )?);
        let queue = Arc::new(PlaybackQueue::restore(Arc::new(PlaybackQueueStore::new(
            database,
        )))?);
        let prefetch = Arc::new(MediaPrefetcher::new(
            Arc::clone(&resolver),
            Arc::clone(&fetcher),
            Arc::clone(&cache),
        ));
        let volume = queue.volume()?.unwrap_or(0.7);
        let mut engine = Self::with_components(
            Arc::new(NativePlaybackBackend {
                resolver,
                fetcher,
                cache: Arc::clone(&cache),
            }),
            queue,
            Some(prefetch),
        );
        engine.audio_cache = Some(cache);
        engine.volume.store(volume.to_bits(), Ordering::Release);
        Ok(engine)
    }

    #[cfg(test)]
    fn with_backend(backend: Arc<dyn PlaybackBackend>) -> Self {
        let database = Arc::new(Database::in_memory().expect("in-memory playback database"));
        let queue = Arc::new(
            PlaybackQueue::restore(Arc::new(PlaybackQueueStore::new(database)))
                .expect("empty playback queue"),
        );
        Self::with_backend_and_queue(backend, queue)
    }

    #[cfg(test)]
    fn with_backend_and_queue(
        backend: Arc<dyn PlaybackBackend>,
        queue: Arc<PlaybackQueue>,
    ) -> Self {
        Self::with_components(backend, queue, None)
    }

    fn with_components(
        backend: Arc<dyn PlaybackBackend>,
        queue: Arc<PlaybackQueue>,
        prefetch: Option<Arc<dyn NextTrackPrefetch>>,
    ) -> Self {
        Self {
            state: Arc::new(StateStore::default()),
            backend,
            queue,
            prefetch,
            queue_control: Mutex::new(()),
            active: Mutex::new(None),
            next_command: AtomicU64::new(1),
            volume: Arc::new(AtomicU32::new(0.7_f32.to_bits())),
            audio_cache: None,
        }
    }

    pub fn audio_cache_stats(&self) -> Result<CacheStats, AppError> {
        self.audio_cache
            .as_ref()
            .map(|cache| cache.stats())
            .ok_or_else(|| AppError::internal("the audio cache is unavailable"))
    }

    pub fn clear_unused_audio_cache(&self) -> Result<CacheStats, AppError> {
        self.audio_cache
            .as_ref()
            .ok_or_else(|| AppError::internal("the audio cache is unavailable"))?
            .clear_unused()
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.state.snapshot()
    }

    pub fn queue_snapshot(&self) -> QueueSnapshot {
        self.queue.snapshot()
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Acquire))
    }

    pub fn set_volume(&self, volume: f32) -> Result<f32, AppError> {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(AppError::invalid_input(
                "playback volume must be between 0 and 1",
            ));
        }
        self.queue.set_volume(volume)?;
        self.volume.store(volume.to_bits(), Ordering::Release);
        let output = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .and_then(|current| current.shared.output());
        if let Some(output) = output {
            output.set_volume(volume);
        }
        Ok(volume)
    }

    pub fn insert_track(&self, track: Track, index: Option<usize>) -> Result<QueueItem, AppError> {
        let item = self.queue.insert(track, index)?;
        self.schedule_prefetch();
        Ok(item)
    }

    pub fn reorder_track(
        &self,
        queue_id: u64,
        new_index: usize,
    ) -> Result<QueueSnapshot, AppError> {
        let snapshot = self.queue.reorder(queue_id, new_index)?;
        self.schedule_prefetch();
        Ok(snapshot)
    }

    pub fn remove_track(&self, queue_id: u64) -> Result<QueueRemoval, AppError> {
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let removal = self.queue.remove(queue_id)?;
        if removal.removed_current {
            self.stop_internal(false)?;
        }
        self.schedule_prefetch();
        Ok(removal)
    }

    pub fn set_playback_mode(&self, mode: PlaybackMode) -> Result<QueueSnapshot, AppError> {
        let snapshot = self.queue.set_mode(mode)?;
        self.schedule_prefetch();
        Ok(snapshot)
    }

    pub fn play_now(
        self: &Arc<Self>,
        track: Track,
        quality: QualityLevel,
    ) -> Result<u64, AppError> {
        validate_quality(quality)?;
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let track = self.queue.play_now(track)?;
        self.play_track(track.id, quality)
    }

    pub fn play_queue_item(
        self: &Arc<Self>,
        queue_id: u64,
        quality: QualityLevel,
    ) -> Result<u64, AppError> {
        validate_quality(quality)?;
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let track = self.queue.play(queue_id)?;
        self.play_track(track.id, quality)
    }

    pub fn clear_queue(&self) -> Result<QueueSnapshot, AppError> {
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.stop_internal(false)?;
        self.queue.clear()
    }

    pub fn next(self: &Arc<Self>, quality: QualityLevel) -> Result<Option<u64>, AppError> {
        validate_quality(quality)?;
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(track) = self.queue.next()? else {
            return Ok(None);
        };
        self.play_track(track.id, quality).map(Some)
    }

    pub fn previous(self: &Arc<Self>, quality: QualityLevel) -> Result<Option<u64>, AppError> {
        validate_quality(quality)?;
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(track) = self.queue.previous()? else {
            return Ok(None);
        };
        self.play_track(track.id, quality).map(Some)
    }

    pub fn set_event_sink(&self, sink: PlaybackEventSink) {
        *self
            .state
            .sink
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sink);
    }

    pub fn set_progress_sink(&self, sink: PlaybackProgressSink) {
        *self
            .state
            .progress_sink
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sink);
    }

    pub fn set_queue_event_sink(&self, sink: QueueEventSink) {
        self.queue.set_event_sink(sink);
    }

    pub fn play_track(
        self: &Arc<Self>,
        track: SourceTrackId,
        quality: QualityLevel,
    ) -> Result<u64, AppError> {
        validate_quality(quality)?;
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let command = self.next_command.fetch_add(1, Ordering::Relaxed);
        self.state.begin(command, track.clone(), 0, true);
        if let Some(previous) = active.take() {
            stop_worker(previous);
        }
        if let Some(prefetch) = &self.prefetch {
            prefetch.cancel();
        }
        let worker = self.spawn_worker(command, track, quality, 0);
        *active = Some(worker);
        Ok(command)
    }

    pub fn pause(&self) -> Result<PlaybackSnapshot, AppError> {
        let active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = active.as_ref().ok_or_else(not_active)?;
        refresh_active_position(&self.state, &current.shared, current.id);
        let current_snapshot = self.state.snapshot();
        if current_snapshot.state == PlaybackState::Paused {
            return Ok(self.state.snapshot());
        }
        if !matches!(
            current_snapshot.state,
            PlaybackState::Resolving | PlaybackState::Buffering | PlaybackState::Playing
        ) {
            return Err(not_active());
        }
        self.persist_position(&current_snapshot.track, current_snapshot.position_ms)?;
        let snapshot = self
            .state
            .transition(
                current.id,
                PlaybackState::Paused,
                Some(false),
                None,
                None,
                None,
                None,
            )
            .ok_or_else(not_active)?;
        if let Some(output) = current.shared.output() {
            output.pause()?;
        }
        Ok(snapshot)
    }

    pub fn resume(&self) -> Result<PlaybackSnapshot, AppError> {
        let active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = active.as_ref().ok_or_else(not_active)?;
        if self.state.snapshot().state != PlaybackState::Paused {
            return Err(not_active());
        }
        if let Some(output) = current.shared.output() {
            output.play()?;
            let snapshot = self
                .state
                .transition(
                    current.id,
                    PlaybackState::Playing,
                    Some(true),
                    None,
                    None,
                    None,
                    None,
                )
                .ok_or_else(not_active)?;
            schedule_next(&self.queue, &self.prefetch, &current.track, current.quality);
            return Ok(snapshot);
        }
        self.state
            .transition(
                current.id,
                PlaybackState::Buffering,
                Some(true),
                None,
                None,
                None,
                None,
            )
            .ok_or_else(not_active)
    }

    pub fn stop(&self) -> Result<PlaybackSnapshot, AppError> {
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.stop_internal(true)
    }

    fn stop_internal(&self, persist_position: bool) -> Result<PlaybackSnapshot, AppError> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if active.is_none() {
            return Ok(self.state.snapshot());
        }
        if persist_position {
            if let Some(current) = active.as_ref() {
                refresh_active_position(&self.state, &current.shared, current.id);
            }
            let snapshot = self.state.snapshot();
            self.persist_position(&snapshot.track, snapshot.position_ms)?;
        }
        let current = active.take().expect("active playback was checked");
        self.state.transition(
            current.id,
            PlaybackState::Stopping,
            Some(false),
            None,
            None,
            None,
            None,
        );
        stop_worker(current);
        if let Some(prefetch) = &self.prefetch {
            prefetch.cancel();
        }
        Ok(self.state.reset())
    }

    pub fn seek(self: &Arc<Self>, position_ms: u64) -> Result<u64, AppError> {
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = active.as_ref().ok_or_else(not_active)?;
        let snapshot = self.state.snapshot();
        if snapshot.duration_ms > 0 && position_ms > snapshot.duration_ms {
            return Err(engine_error(
                AppErrorKind::InvalidInput,
                "playback_seek_out_of_range",
            ));
        }
        let command = self.next_command.fetch_add(1, Ordering::Relaxed);
        let track = current.track.clone();
        let quality = current.quality;
        let play_when_ready = self.state.play_when_ready();
        self.persist_position(&snapshot.track, position_ms)?;
        if matches!(
            snapshot.state,
            PlaybackState::Playing | PlaybackState::Paused | PlaybackState::Buffering
        ) && current.shared.output().is_some()
        {
            self.state
                .seek(current.id, position_ms, play_when_ready)
                .ok_or_else(not_active)?;
            if let Some(output) = current.shared.output() {
                output.pause()?;
            }
            current.shared.request_seek(position_ms);
            return Ok(current.id);
        }
        self.state
            .begin(command, track.clone(), position_ms, play_when_ready);
        if let Some(previous) = active.take() {
            stop_worker(previous);
        }
        *active = Some(self.spawn_worker(command, track, quality, position_ms));
        Ok(command)
    }

    fn spawn_worker(
        self: &Arc<Self>,
        command: u64,
        track: SourceTrackId,
        quality: QualityLevel,
        start_at_ms: u64,
    ) -> ActivePlayback {
        let shared = Arc::new(ActiveShared {
            start_at_ms: AtomicU64::new(start_at_ms),
            volume: Arc::clone(&self.volume),
            ..ActiveShared::default()
        });
        let worker_shared = Arc::clone(&shared);
        let progress_shared = Arc::clone(&shared);
        let progress_state = Arc::clone(&self.state);
        let services = WorkerServices {
            state: Arc::clone(&self.state),
            backend: Arc::clone(&self.backend),
            queue: Arc::clone(&self.queue),
            prefetch: self.prefetch.clone(),
        };
        let worker_track = track.clone();
        let engine = Arc::downgrade(self);
        let progress_worker = thread::spawn(move || {
            run_progress(progress_state, progress_shared, command);
        });
        let worker = thread::spawn(move || {
            run_playback(
                services,
                worker_shared,
                command,
                worker_track,
                quality,
                start_at_ms,
                engine,
            );
        });
        ActivePlayback {
            id: command,
            track,
            quality,
            shared,
            worker: Some(worker),
            progress_worker: Some(progress_worker),
        }
    }

    fn persist_position(
        &self,
        track: &Option<SourceTrackId>,
        position_ms: u64,
    ) -> Result<(), AppError> {
        let is_current = track.as_ref().is_some_and(|track| {
            self.queue
                .current()
                .is_some_and(|current| current.id == *track)
        });
        if is_current {
            self.queue.set_position(position_ms)?;
        }
        Ok(())
    }

    fn schedule_prefetch(&self) {
        if self.state.snapshot().state != PlaybackState::Playing {
            return;
        }
        let active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(current) = active.as_ref() else {
            return;
        };
        schedule_next(&self.queue, &self.prefetch, &current.track, current.quality);
    }

    fn play_next_after_end(self: &Arc<Self>, ended_command: u64) {
        let _control = self
            .queue_control
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let quality = {
            let active = self
                .active
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let Some(current) = active.as_ref() else {
                return;
            };
            if current.id != ended_command || self.state.snapshot().state != PlaybackState::Ended {
                return;
            }
            current.quality
        };
        let next = self.queue.next().and_then(|track| {
            track
                .map(|track| self.play_track(track.id, quality).map(|_| ()))
                .transpose()
        });
        if let Err(error) = next {
            self.state.transition(
                ended_command,
                PlaybackState::Error,
                Some(false),
                None,
                None,
                Some(error),
                None,
            );
        }
    }
}

impl Drop for PlaybackEngine {
    fn drop(&mut self) {
        if let Some(prefetch) = &self.prefetch {
            prefetch.cancel();
        }
        if let Some(current) = self
            .active
            .get_mut()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
        {
            refresh_active_position(&self.state, &current.shared, current.id);
        }
        let snapshot = self.state.snapshot();
        let _ = self.persist_position(&snapshot.track, snapshot.position_ms);
        let current = self
            .active
            .get_mut()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(current) = current {
            stop_worker(current);
        }
    }
}

struct ActivePlayback {
    id: u64,
    track: SourceTrackId,
    quality: QualityLevel,
    shared: Arc<ActiveShared>,
    worker: Option<thread::JoinHandle<()>>,
    progress_worker: Option<thread::JoinHandle<()>>,
}

#[derive(Default)]
struct ActiveShared {
    cancellation: CancellationToken,
    output: Mutex<Option<Arc<dyn PlaybackAudioOutput>>>,
    audio_info: Mutex<Option<AudioInfo>>,
    seek: Mutex<Option<u64>>,
    seek_interrupt: Mutex<CancellationToken>,
    start_at_ms: AtomicU64,
    sent_frames: AtomicU64,
    volume: Arc<AtomicU32>,
}

impl ActiveShared {
    fn output(&self) -> Option<Arc<dyn PlaybackAudioOutput>> {
        self.output
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn audio_info(&self) -> Option<AudioInfo> {
        self.audio_info
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn request_seek(&self, position_ms: u64) {
        *self.seek.lock().unwrap_or_else(|error| error.into_inner()) = Some(position_ms);
        let mut interrupt = self
            .seek_interrupt
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        interrupt.cancel();
        *interrupt = CancellationToken::default();
    }

    fn take_seek(&self) -> Option<u64> {
        self.seek
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }

    fn seek_pending(&self) -> bool {
        self.seek
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some()
    }

    fn pending_seek(&self) -> Option<u64> {
        *self.seek.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn seek_interrupt(&self) -> CancellationToken {
        self.seek_interrupt
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn reset_position(&self, position_ms: u64) {
        self.start_at_ms.store(position_ms, Ordering::Release);
        self.sent_frames.store(0, Ordering::Release);
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Acquire))
    }
}

fn stop_worker(mut active: ActivePlayback) {
    active.shared.cancellation.cancel();
    if let Some(output) = active.shared.output() {
        let _ = output.pause();
    }
    if let Some(worker) = active.worker.take() {
        let _ = worker.join();
    }
    if let Some(worker) = active.progress_worker.take() {
        let _ = worker.join();
    }
}

trait PlaybackBackend: Send + Sync + 'static {
    fn load(
        &self,
        track: &SourceTrackId,
        quality: QualityLevel,
        start_at_ms: u64,
        cancellation: &CancellationToken,
    ) -> Result<LoadedMedia, AppError>;
}

struct LoadedMedia {
    decoder: Box<dyn AudioDecode>,
    output: Arc<dyn PlaybackAudioOutput>,
}

trait AudioDecode: Send {
    fn info(&self) -> &AudioInfo;
    fn seek(&mut self, position_ms: u64) -> Result<(), AppError>;
    fn next_chunk(&mut self) -> Result<Option<PcmChunk>, AppError>;
}

impl AudioDecode for AudioDecoder {
    fn info(&self) -> &AudioInfo {
        self.info()
    }

    fn seek(&mut self, position_ms: u64) -> Result<(), AppError> {
        self.seek(position_ms)
    }

    fn next_chunk(&mut self) -> Result<Option<PcmChunk>, AppError> {
        self.next_chunk()
    }
}

trait PlaybackAudioOutput: Send + Sync + 'static {
    fn send(
        &self,
        chunk: PcmChunk,
        cancellation: &CancellationToken,
        seek_interrupt: &CancellationToken,
    ) -> Result<(), AppError>;
    fn flush(&self);
    fn play(&self) -> Result<(), AppError>;
    fn pause(&self) -> Result<(), AppError>;
    fn rendered_frames(&self) -> u64;
    fn stream_failed(&self) -> bool;
    fn set_volume(&self, volume: f32);
}

struct NativePlaybackOutput {
    output: AudioOutput,
    sender: PcmOutputSender,
}

impl PlaybackAudioOutput for NativePlaybackOutput {
    fn send(
        &self,
        chunk: PcmChunk,
        cancellation: &CancellationToken,
        seek_interrupt: &CancellationToken,
    ) -> Result<(), AppError> {
        self.sender
            .send_interruptible(chunk, cancellation, Some(seek_interrupt))
    }

    fn flush(&self) {
        self.output.flush();
    }

    fn play(&self) -> Result<(), AppError> {
        self.output.play()
    }

    fn pause(&self) -> Result<(), AppError> {
        self.output.pause()
    }

    fn rendered_frames(&self) -> u64 {
        self.output.stats().rendered_frames
    }

    fn stream_failed(&self) -> bool {
        self.output.stream_failed()
    }

    fn set_volume(&self, volume: f32) {
        self.output.set_volume(volume);
    }
}

struct NativePlaybackBackend {
    resolver: Arc<MediaResolutionService>,
    fetcher: Arc<MediaFetchService>,
    cache: Arc<AudioCache>,
}

impl PlaybackBackend for NativePlaybackBackend {
    fn load(
        &self,
        track: &SourceTrackId,
        quality: QualityLevel,
        start_at_ms: u64,
        cancellation: &CancellationToken,
    ) -> Result<LoadedMedia, AppError> {
        let loaded = load_media(
            &self.resolver,
            &self.fetcher,
            &self.cache,
            track,
            quality,
            cancellation,
        )?;
        let mut decoder = match loaded {
            LoadedSource::Cached(cached) => AudioDecoder::open_cached(cached)?,
            LoadedSource::Fetched(fetched) => AudioDecoder::open(fetched)?,
        };
        if start_at_ms > 0 {
            decoder.seek(start_at_ms)?;
        }
        let output = AudioOutput::new(decoder.info())?;
        let sender = output.sender();
        Ok(LoadedMedia {
            decoder: Box::new(decoder),
            output: Arc::new(NativePlaybackOutput { output, sender }),
        })
    }
}

struct WorkerServices {
    state: Arc<StateStore>,
    backend: Arc<dyn PlaybackBackend>,
    queue: Arc<PlaybackQueue>,
    prefetch: Option<Arc<dyn NextTrackPrefetch>>,
}

fn run_playback(
    services: WorkerServices,
    shared: Arc<ActiveShared>,
    command: u64,
    track: SourceTrackId,
    quality: QualityLevel,
    start_at_ms: u64,
    engine: Weak<PlaybackEngine>,
) {
    let WorkerServices {
        state,
        backend,
        queue,
        prefetch,
    } = services;
    let loaded = backend.load(&track, quality, start_at_ms, &shared.cancellation);
    let mut loaded = match loaded {
        Ok(loaded) => loaded,
        Err(error) => {
            fail(&state, &shared, command, error);
            return;
        }
    };
    if shared.cancellation.is_cancelled() {
        return;
    }
    let info = loaded.decoder.info().clone();
    loaded.output.set_volume(shared.volume());
    let duration_ms = info.duration_ms.unwrap_or(0);
    *shared
        .audio_info
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(info.clone());
    *shared
        .output
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(Arc::clone(&loaded.output));
    let initial_state = if state.play_when_ready() {
        PlaybackState::Buffering
    } else {
        PlaybackState::Paused
    };
    state.transition(
        command,
        initial_state,
        None,
        Some(start_at_ms),
        Some(duration_ms),
        None,
        (initial_state == PlaybackState::Buffering).then_some(true),
    );
    if shared.cancellation.is_cancelled() {
        return;
    }
    if state.play_when_ready() {
        if let Err(error) = loaded.output.play() {
            fail(&state, &shared, command, error);
            return;
        }
        let playing = state.transition(
            command,
            PlaybackState::Playing,
            None,
            None,
            None,
            None,
            Some(true),
        );
        if playing.is_none() {
            let _ = loaded.output.pause();
        } else {
            schedule_next(&queue, &prefetch, &track, quality);
        }
    } else if let Err(error) = loaded.output.pause() {
        fail(&state, &shared, command, error);
        return;
    }

    'playback: loop {
        if shared.cancellation.is_cancelled() {
            return;
        }
        if let Err(error) = process_seek(&state, &shared, command, &mut loaded) {
            fail(&state, &shared, command, error);
            return;
        }
        loop {
            if shared.cancellation.is_cancelled() {
                return;
            }
            if shared.seek_pending() {
                continue 'playback;
            }
            if loaded.output.stream_failed() {
                fail(
                    &state,
                    &shared,
                    command,
                    engine_error(AppErrorKind::Playback, "playback_output_stream_failed"),
                );
                return;
            }
            if !state.play_when_ready() {
                thread::sleep(CONTROL_POLL_INTERVAL);
                continue;
            }
            match loaded.decoder.next_chunk() {
                Ok(Some(chunk)) => {
                    let frames = chunk.frames as u64;
                    if let Err(error) =
                        loaded
                            .output
                            .send(chunk, &shared.cancellation, &shared.seek_interrupt())
                    {
                        if shared.seek_pending() {
                            continue 'playback;
                        }
                        fail(&state, &shared, command, error);
                        return;
                    }
                    shared.sent_frames.fetch_add(frames, Ordering::AcqRel);
                }
                Ok(None) => break,
                Err(error) => {
                    fail(&state, &shared, command, error);
                    return;
                }
            }
        }
        while !shared.cancellation.is_cancelled()
            && loaded.output.rendered_frames() < shared.sent_frames.load(Ordering::Acquire)
        {
            if shared.seek_pending() {
                continue 'playback;
            }
            if loaded.output.stream_failed() {
                fail(
                    &state,
                    &shared,
                    command,
                    engine_error(AppErrorKind::Playback, "playback_output_stream_failed"),
                );
                return;
            }
            thread::sleep(CONTROL_POLL_INTERVAL);
        }
        if shared.seek_pending() {
            continue 'playback;
        }
        if shared.cancellation.is_cancelled() {
            return;
        }
        let _ = loaded.output.pause();
        let final_position = if duration_ms > 0 {
            duration_ms
        } else {
            position_from_frames(
                shared.start_at_ms.load(Ordering::Acquire),
                shared.sent_frames.load(Ordering::Acquire),
                info.sample_rate_hz,
            )
        };
        let ended = state.transition(
            command,
            PlaybackState::Ended,
            Some(false),
            Some(final_position),
            None,
            None,
            None,
        );
        if ended.is_none() {
            return;
        }
        thread::spawn(move || {
            if let Some(engine) = engine.upgrade() {
                engine.play_next_after_end(command);
            }
        });
        break;
    }
}

fn process_seek(
    state: &StateStore,
    shared: &ActiveShared,
    command: u64,
    loaded: &mut LoadedMedia,
) -> Result<(), AppError> {
    let Some(position_ms) = shared.take_seek() else {
        return Ok(());
    };
    loaded.decoder.seek(position_ms)?;
    loaded.output.flush();
    shared.reset_position(position_ms);
    if shared.cancellation.is_cancelled() {
        return Ok(());
    }
    if state.play_when_ready() {
        loaded.output.play()?;
        let playing = state.transition(
            command,
            PlaybackState::Playing,
            Some(true),
            Some(position_ms),
            None,
            None,
            None,
        );
        if playing.is_none() {
            let _ = loaded.output.pause();
        }
    } else {
        loaded.output.pause()?;
        state.transition(
            command,
            PlaybackState::Paused,
            Some(false),
            Some(position_ms),
            None,
            None,
            None,
        );
    }
    Ok(())
}

fn schedule_next(
    queue: &PlaybackQueue,
    prefetch: &Option<Arc<dyn NextTrackPrefetch>>,
    current: &SourceTrackId,
    quality: QualityLevel,
) {
    let Some(prefetch) = prefetch else {
        return;
    };
    if queue.current().is_none_or(|track| track.id != *current) {
        prefetch.cancel();
        return;
    }
    if let Some(next) = queue.prepare_next() {
        prefetch.schedule(next.id, quality);
    } else {
        prefetch.cancel();
    }
}

fn run_progress(state: Arc<StateStore>, shared: Arc<ActiveShared>, command: u64) {
    loop {
        if shared.cancellation.is_cancelled() {
            return;
        }
        let snapshot = state.snapshot();
        if snapshot.command_version != command
            || matches!(
                snapshot.state,
                PlaybackState::Idle
                    | PlaybackState::Stopping
                    | PlaybackState::Ended
                    | PlaybackState::Error
            )
        {
            return;
        }
        if snapshot.state == PlaybackState::Playing {
            if let Some((position_ms, buffered_ms)) = progress_values(&shared, snapshot.duration_ms)
            {
                state.publish_progress(command, position_ms, snapshot.duration_ms, buffered_ms);
            }
        }
        let deadline = Instant::now() + PROGRESS_INTERVAL;
        if !tauri::async_runtime::block_on(sleep_until(deadline, &shared.cancellation)) {
            return;
        }
    }
}

fn refresh_active_position(state: &StateStore, shared: &ActiveShared, command: u64) {
    let duration_ms = state.snapshot().duration_ms;
    if let Some(position_ms) = shared.pending_seek() {
        state.set_position(command, position_ms);
        return;
    }
    if let Some((position_ms, _)) = progress_values(shared, duration_ms) {
        state.set_position(command, position_ms);
    }
}

fn progress_values(shared: &ActiveShared, duration_ms: u64) -> Option<(u64, u64)> {
    let output = shared.output()?;
    let info = shared.audio_info()?;
    let rendered_frames = output.rendered_frames();
    let mut position = position_from_frames(
        shared.start_at_ms.load(Ordering::Acquire),
        rendered_frames,
        info.sample_rate_hz,
    );
    if duration_ms > 0 {
        position = position.min(duration_ms);
    }
    let buffered_frames = shared
        .sent_frames
        .load(Ordering::Acquire)
        .saturating_sub(rendered_frames);
    let mut buffered_ms = position_from_frames(0, buffered_frames, info.sample_rate_hz);
    if duration_ms > position {
        buffered_ms = buffered_ms.min(duration_ms - position);
    } else if duration_ms > 0 {
        buffered_ms = 0;
    }
    Some((position, buffered_ms))
}

fn position_from_frames(start_at_ms: u64, frames: u64, sample_rate_hz: u32) -> u64 {
    let elapsed = (u128::from(frames) * 1_000) / u128::from(sample_rate_hz);
    u64::try_from(u128::from(start_at_ms) + elapsed).unwrap_or(u64::MAX)
}

fn fail(state: &StateStore, shared: &ActiveShared, command: u64, error: AppError) {
    if shared.cancellation.is_cancelled() || error.kind == AppErrorKind::Cancelled {
        return;
    }
    if let Some(output) = shared.output() {
        let _ = output.pause();
    }
    state.transition(
        command,
        PlaybackState::Error,
        Some(false),
        None,
        None,
        Some(error),
        None,
    );
}

#[derive(Default)]
struct StateStore {
    inner: Mutex<EngineState>,
    publication: Mutex<()>,
    sink: Mutex<Option<PlaybackEventSink>>,
    progress_sink: Mutex<Option<PlaybackProgressSink>>,
}

#[derive(Default)]
struct EngineState {
    snapshot: SnapshotState,
    play_when_ready: bool,
}

#[derive(Default)]
struct SnapshotState {
    version: u64,
    state_version: u64,
    command_version: u64,
    state: Option<PlaybackState>,
    track: Option<SourceTrackId>,
    error: Option<AppError>,
    position_ms: u64,
    duration_ms: u64,
}

impl StateStore {
    fn snapshot(&self) -> PlaybackSnapshot {
        let state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        snapshot(&state.snapshot)
    }

    fn play_when_ready(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .play_when_ready
    }

    fn begin(&self, command: u64, track: SourceTrackId, position_ms: u64, play: bool) {
        self.update(None, |state| {
            state.snapshot.command_version = command;
            state.snapshot.state = Some(if play {
                PlaybackState::Resolving
            } else {
                PlaybackState::Paused
            });
            state.snapshot.track = Some(track);
            state.snapshot.error = None;
            state.snapshot.position_ms = position_ms;
            state.snapshot.duration_ms = 0;
            state.play_when_ready = play;
        });
    }

    fn seek(&self, command: u64, position_ms: u64, play: bool) -> Option<PlaybackSnapshot> {
        self.update_scoped(Some(command), None, |state| {
            state.snapshot.state = Some(if play {
                PlaybackState::Buffering
            } else {
                PlaybackState::Paused
            });
            state.snapshot.error = None;
            state.snapshot.position_ms = position_ms;
            state.play_when_ready = play;
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn transition(
        &self,
        command: u64,
        playback_state: PlaybackState,
        play: Option<bool>,
        position_ms: Option<u64>,
        duration_ms: Option<u64>,
        error: Option<AppError>,
        require_play: Option<bool>,
    ) -> Option<PlaybackSnapshot> {
        self.update_scoped(Some(command), require_play, |state| {
            state.snapshot.state = Some(playback_state);
            if let Some(play) = play {
                state.play_when_ready = play;
            }
            if let Some(position_ms) = position_ms {
                state.snapshot.position_ms = position_ms;
            }
            if let Some(duration_ms) = duration_ms {
                state.snapshot.duration_ms = duration_ms;
            }
            if error.is_some() {
                state.snapshot.error = error;
            }
        })
    }

    fn set_position(&self, command: u64, position_ms: u64) {
        let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        if state.snapshot.command_version == command {
            state.snapshot.position_ms = position_ms;
        }
    }

    fn publish_progress(&self, command: u64, position_ms: u64, duration_ms: u64, buffered_ms: u64) {
        let _publication = self
            .publication
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let event = {
            let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            if state.snapshot.command_version != command
                || state.snapshot.state != Some(PlaybackState::Playing)
            {
                return;
            }
            state.snapshot.position_ms = position_ms;
            state.snapshot.duration_ms = duration_ms;
            state.snapshot.version = state.snapshot.version.saturating_add(1);
            VersionedEvent {
                version: state.snapshot.version,
                payload: PlaybackProgressEvent {
                    state_version: state.snapshot.state_version,
                    position_ms,
                    duration_ms,
                    buffered_ms,
                },
            }
        };
        let sink = self
            .progress_sink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(sink) = sink {
            sink(event);
        }
    }

    fn reset(&self) -> PlaybackSnapshot {
        self.update(None, |state| {
            state.snapshot.command_version = 0;
            state.snapshot.state = Some(PlaybackState::Idle);
            state.snapshot.track = None;
            state.snapshot.error = None;
            state.snapshot.position_ms = 0;
            state.snapshot.duration_ms = 0;
            state.play_when_ready = false;
        })
        .expect("reset is not generation scoped")
    }

    fn update(
        &self,
        command: Option<u64>,
        update: impl FnOnce(&mut EngineState),
    ) -> Option<PlaybackSnapshot> {
        self.update_scoped(command, None, update)
    }

    fn update_scoped(
        &self,
        command: Option<u64>,
        require_play: Option<bool>,
        update: impl FnOnce(&mut EngineState),
    ) -> Option<PlaybackSnapshot> {
        let _publication = self
            .publication
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let snapshot = {
            let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            if command.is_some_and(|command| state.snapshot.command_version != command) {
                return None;
            }
            if require_play.is_some_and(|required| state.play_when_ready != required) {
                return None;
            }
            update(&mut state);
            state.snapshot.version = state.snapshot.version.saturating_add(1);
            state.snapshot.state_version = state.snapshot.version;
            snapshot(&state.snapshot)
        };
        let sink = self
            .sink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(sink) = sink {
            sink(VersionedEvent {
                version: snapshot.version,
                payload: PlaybackStateEvent {
                    state: snapshot.state,
                    track: snapshot.track.clone(),
                    error: snapshot.error.clone(),
                },
            });
        }
        Some(snapshot)
    }
}

fn snapshot(state: &SnapshotState) -> PlaybackSnapshot {
    PlaybackSnapshot {
        version: state.version,
        state_version: state.state_version,
        command_version: state.command_version,
        state: state.state.unwrap_or(PlaybackState::Idle),
        track: state.track.clone(),
        error: state.error.clone(),
        position_ms: state.position_ms,
        duration_ms: state.duration_ms,
    }
}

fn validate_quality(quality: QualityLevel) -> Result<(), AppError> {
    if matches!(
        quality,
        QualityLevel::Standard | QualityLevel::High | QualityLevel::Lossless
    ) {
        Ok(())
    } else {
        Err(engine_error(
            AppErrorKind::InvalidInput,
            "playback_quality_unsupported",
        ))
    }
}

#[cfg(test)]
fn cancelled(source: crate::domain::MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Cancelled,
        "playback_resolve_cancelled",
        "media resolution was cancelled",
    )
    .with_provider(source)
}

fn not_active() -> AppError {
    engine_error(AppErrorKind::InvalidInput, "playback_not_active")
}

fn engine_error(kind: AppErrorKind, code: &str) -> AppError {
    AppError::new(kind, code, "playback command failed")
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::atomic::{AtomicBool, AtomicU64},
    };

    use super::*;
    use crate::domain::{model::Availability, AppErrorKind, MusicSource};

    struct StubBackend {
        starts: Mutex<Vec<u64>>,
        seeks: Arc<Mutex<Vec<u64>>>,
        tracks: Mutex<Vec<SourceTrackId>>,
        output: Arc<StubOutput>,
        block_load: AtomicBool,
        decode_error: AtomicBool,
    }

    impl StubBackend {
        fn new() -> Self {
            Self {
                starts: Mutex::new(Vec::new()),
                seeks: Arc::new(Mutex::new(Vec::new())),
                tracks: Mutex::new(Vec::new()),
                output: Arc::new(StubOutput::default()),
                block_load: AtomicBool::new(false),
                decode_error: AtomicBool::new(false),
            }
        }
    }

    #[derive(Default)]
    struct StubPrefetch {
        tracks: Mutex<Vec<SourceTrackId>>,
        cancellations: AtomicU64,
    }

    impl NextTrackPrefetch for StubPrefetch {
        fn schedule(&self, track: SourceTrackId, _quality: QualityLevel) {
            self.tracks
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(track);
        }

        fn cancel(&self) {
            self.cancellations.fetch_add(1, Ordering::AcqRel);
        }
    }

    impl PlaybackBackend for StubBackend {
        fn load(
            &self,
            track: &SourceTrackId,
            _quality: QualityLevel,
            start_at_ms: u64,
            cancellation: &CancellationToken,
        ) -> Result<LoadedMedia, AppError> {
            self.starts
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(start_at_ms);
            self.tracks
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(track.clone());
            while self.block_load.load(Ordering::Acquire) {
                if cancellation.is_cancelled() {
                    return Err(cancelled(MusicSource::Netease));
                }
                thread::sleep(Duration::from_millis(2));
            }
            self.output.reset();
            Ok(LoadedMedia {
                decoder: Box::new(StubDecoder {
                    info: audio_info(),
                    seeks: Arc::clone(&self.seeks),
                    chunks: VecDeque::from([
                        PcmChunk {
                            samples: vec![0.0; 1_000],
                            frames: 1_000,
                        },
                        PcmChunk {
                            samples: vec![0.0; 1_000],
                            frames: 1_000,
                        },
                    ]),
                    fail: self.decode_error.load(Ordering::Acquire),
                }),
                output: Arc::clone(&self.output) as Arc<dyn PlaybackAudioOutput>,
            })
        }
    }

    struct StubDecoder {
        info: AudioInfo,
        seeks: Arc<Mutex<Vec<u64>>>,
        chunks: VecDeque<PcmChunk>,
        fail: bool,
    }

    impl AudioDecode for StubDecoder {
        fn info(&self) -> &AudioInfo {
            &self.info
        }

        fn seek(&mut self, position_ms: u64) -> Result<(), AppError> {
            self.seeks
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(position_ms);
            Ok(())
        }

        fn next_chunk(&mut self) -> Result<Option<PcmChunk>, AppError> {
            if self.fail {
                return Err(engine_error(
                    AppErrorKind::Playback,
                    "synthetic_decode_failure",
                ));
            }
            Ok(self.chunks.pop_front())
        }
    }

    #[derive(Default)]
    struct StubOutput {
        playing: AtomicBool,
        auto_render: AtomicBool,
        rendered: AtomicU64,
        sent_frames: AtomicU64,
        flushes: AtomicU64,
        stream_failed: AtomicBool,
        fail_play: AtomicBool,
        volume: AtomicU32,
    }

    impl StubOutput {
        fn reset(&self) {
            self.playing.store(false, Ordering::Release);
            self.rendered.store(0, Ordering::Release);
            self.sent_frames.store(0, Ordering::Release);
        }
    }

    impl PlaybackAudioOutput for StubOutput {
        fn send(
            &self,
            chunk: PcmChunk,
            _cancellation: &CancellationToken,
            _seek_interrupt: &CancellationToken,
        ) -> Result<(), AppError> {
            self.sent_frames
                .fetch_add(chunk.frames as u64, Ordering::AcqRel);
            if self.auto_render.load(Ordering::Acquire) {
                self.rendered
                    .fetch_add(chunk.frames as u64, Ordering::AcqRel);
            }
            Ok(())
        }

        fn flush(&self) {
            self.rendered.store(0, Ordering::Release);
            self.sent_frames.store(0, Ordering::Release);
            self.flushes.fetch_add(1, Ordering::AcqRel);
        }

        fn play(&self) -> Result<(), AppError> {
            if self.fail_play.load(Ordering::Acquire) {
                return Err(engine_error(
                    AppErrorKind::Playback,
                    "synthetic_output_start_failure",
                ));
            }
            self.playing.store(true, Ordering::Release);
            Ok(())
        }

        fn pause(&self) -> Result<(), AppError> {
            self.playing.store(false, Ordering::Release);
            Ok(())
        }

        fn rendered_frames(&self) -> u64 {
            self.rendered.load(Ordering::Acquire)
        }

        fn stream_failed(&self) -> bool {
            self.stream_failed.load(Ordering::Acquire)
        }

        fn set_volume(&self, volume: f32) {
            self.volume.store(volume.to_bits(), Ordering::Release);
        }
    }

    fn audio_info() -> AudioInfo {
        AudioInfo {
            format: "synthetic".to_string(),
            codec: "synthetic".to_string(),
            sample_rate_hz: 1_000,
            channels: 1,
            duration_ms: Some(2_000),
        }
    }

    fn track() -> SourceTrackId {
        track_id("123")
    }

    fn track_id(id: &str) -> SourceTrackId {
        SourceTrackId::new(MusicSource::Netease, id).expect("track ID")
    }

    fn queue_track(id: &str) -> Track {
        Track {
            id: track_id(id),
            title: format!("Track {id}"),
            artists: Vec::new(),
            album: None,
            duration_ms: 2_000,
            qualities: Vec::new(),
            availability: Availability::Available,
        }
    }

    fn engine() -> (Arc<PlaybackEngine>, Arc<StubBackend>) {
        let backend = Arc::new(StubBackend::new());
        backend.output.auto_render.store(true, Ordering::Release);
        let engine = Arc::new(PlaybackEngine::with_backend(backend.clone()));
        (engine, backend)
    }

    fn engine_with_prefetch() -> (Arc<PlaybackEngine>, Arc<StubBackend>, Arc<StubPrefetch>) {
        let backend = Arc::new(StubBackend::new());
        backend.output.auto_render.store(false, Ordering::Release);
        let prefetch = Arc::new(StubPrefetch::default());
        let database = Arc::new(Database::in_memory().expect("in-memory playback database"));
        let queue = Arc::new(
            PlaybackQueue::restore(Arc::new(PlaybackQueueStore::new(database)))
                .expect("empty playback queue"),
        );
        let engine = Arc::new(PlaybackEngine::with_components(
            backend.clone(),
            queue,
            Some(prefetch.clone()),
        ));
        (engine, backend, prefetch)
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !condition() {
            assert!(Instant::now() < deadline, "condition timed out");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn plays_to_end_and_emits_monotonic_versioned_states() {
        let (engine, backend) = engine();
        let events = Arc::new(Mutex::new(Vec::new()));
        let event_copy = Arc::clone(&events);
        engine.set_event_sink(Arc::new(move |event| {
            event_copy
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(event);
        }));
        engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| engine.snapshot().state == PlaybackState::Ended);
        assert_eq!(backend.output.sent_frames.load(Ordering::Acquire), 2_000);
        assert_eq!(engine.snapshot().position_ms, 2_000);
        let events = events.lock().unwrap_or_else(|error| error.into_inner());
        assert!(events
            .iter()
            .any(|event| event.payload.state == PlaybackState::Playing));
        assert!(events
            .iter()
            .map(|event| event.version)
            .is_sorted_by(|left, right| left < right));
    }

    #[test]
    fn natural_end_advances_the_persistent_queue_once() {
        let (engine, backend) = engine();
        backend.block_load.store(true, Ordering::Release);
        engine
            .play_now(queue_track("1"), QualityLevel::High)
            .expect("play first");
        engine
            .insert_track(queue_track("2"), None)
            .expect("queue second");
        backend.block_load.store(false, Ordering::Release);

        wait_until(|| {
            engine.snapshot().state == PlaybackState::Ended
                && engine.snapshot().track == Some(track_id("2"))
        });
        assert_eq!(engine.queue_snapshot().current_index, Some(1));
        assert_eq!(
            backend
                .tracks
                .lock()
                .expect("tracks")
                .iter()
                .map(|track| track.native_id.as_str())
                .collect::<Vec<_>>(),
            vec!["1", "2"]
        );
    }

    #[test]
    fn cancelled_load_cannot_replace_the_latest_playback() {
        let (engine, backend) = engine();
        backend.block_load.store(true, Ordering::Release);
        backend.output.auto_render.store(false, Ordering::Release);
        let events = Arc::new(Mutex::new(Vec::new()));
        let event_copy = Arc::clone(&events);
        engine.set_event_sink(Arc::new(move |event| {
            event_copy
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(event);
        }));
        engine
            .play_track(track_id("old"), QualityLevel::High)
            .expect("play old");
        wait_until(|| backend.starts.lock().expect("starts").len() == 1);
        engine
            .play_track(track_id("new"), QualityLevel::High)
            .expect("play new");
        backend.block_load.store(false, Ordering::Release);

        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        assert_eq!(engine.snapshot().track, Some(track_id("new")));
        assert!(!events
            .lock()
            .expect("events")
            .iter()
            .any(|event| event.payload.state == PlaybackState::Error));
        engine.stop().expect("stop latest playback");
    }

    #[test]
    fn pause_resume_and_stop_keep_one_playback_generation() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        let command = engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        let paused = engine.pause().expect("pause");
        assert_eq!(paused.state, PlaybackState::Paused);
        assert_eq!(paused.command_version, command);
        assert!(!backend.output.playing.load(Ordering::Acquire));
        let resumed = engine.resume().expect("resume");
        assert_eq!(resumed.state, PlaybackState::Playing);
        assert_eq!(resumed.command_version, command);
        assert!(backend.output.playing.load(Ordering::Acquire));
        let stopped = engine.stop().expect("stop");
        assert_eq!(stopped.state, PlaybackState::Idle);
        assert_eq!(stopped.command_version, 0);
        assert_eq!(stopped.version, resumed.version + 2);
    }

    #[test]
    fn volume_persists_and_reaches_the_active_output() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        assert!((engine.volume() - 0.7).abs() < 0.000_1);
        assert!(engine.set_volume(f32::NAN).is_err());
        assert!(engine.set_volume(1.1).is_err());
        engine.set_volume(0.35).expect("persist volume");
        assert!(
            (engine
                .queue
                .volume()
                .expect("load volume")
                .expect("stored volume")
                - 0.35)
                .abs()
                < 0.000_1
        );

        engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        assert!(
            (f32::from_bits(backend.output.volume.load(Ordering::Acquire)) - 0.35).abs() < 0.000_1
        );
        engine.set_volume(0.6).expect("change active volume");
        assert!(
            (f32::from_bits(backend.output.volume.load(Ordering::Acquire)) - 0.6).abs() < 0.000_1
        );
        engine.stop().expect("stop");
    }

    #[test]
    fn seek_reuses_the_active_decoder_and_flushes_stale_output() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        let first = engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        let second = engine.seek(500).expect("seek");
        assert_eq!(second, first);
        wait_until(|| !backend.seeks.lock().expect("seeks").is_empty());
        assert_eq!(*backend.starts.lock().expect("starts"), vec![0]);
        assert_eq!(*backend.seeks.lock().expect("seeks"), vec![500]);
        assert_eq!(backend.output.flushes.load(Ordering::Acquire), 1);
        assert_eq!(engine.snapshot().command_version, second);
        engine.stop().expect("stop");
    }

    #[test]
    fn stop_cancels_a_pending_load() {
        let (engine, backend) = engine();
        backend.block_load.store(true, Ordering::Release);
        engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| backend.starts.lock().expect("starts").len() == 1);
        let stopped = engine.stop().expect("stop pending load");
        assert_eq!(stopped.state, PlaybackState::Idle);
        assert_eq!(stopped.track, None);
    }

    #[test]
    fn decode_failures_are_classified_and_seek_bounds_are_checked() {
        let (engine, backend) = engine();
        backend.decode_error.store(true, Ordering::Release);
        engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| engine.snapshot().state == PlaybackState::Error);
        assert_eq!(
            engine
                .snapshot()
                .error
                .as_ref()
                .map(|error| error.code.as_str()),
            Some("synthetic_decode_failure")
        );
        let error = engine.seek(2_001).expect_err("seek beyond duration");
        assert_eq!(error.code, "playback_seek_out_of_range");
        assert_eq!(error.kind, AppErrorKind::InvalidInput);
    }

    #[test]
    fn output_device_loss_and_start_failures_are_classified() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        backend.output.stream_failed.store(true, Ordering::Release);
        wait_until(|| engine.snapshot().state == PlaybackState::Error);
        assert_eq!(
            engine
                .snapshot()
                .error
                .as_ref()
                .map(|error| error.code.as_str()),
            Some("playback_output_stream_failed")
        );

        let (start_engine, start_backend) = self::engine();
        start_backend
            .output
            .fail_play
            .store(true, Ordering::Release);
        start_engine
            .play_track(track(), QualityLevel::High)
            .expect("start playback command");
        wait_until(|| start_engine.snapshot().state == PlaybackState::Error);
        assert_eq!(
            start_engine
                .snapshot()
                .error
                .as_ref()
                .map(|error| error.code.as_str()),
            Some("synthetic_output_start_failure")
        );
    }

    #[test]
    fn stale_end_control_cannot_advance_a_replaced_generation() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        engine
            .play_now(queue_track("1"), QualityLevel::High)
            .expect("play first");
        engine
            .insert_track(queue_track("2"), None)
            .expect("queue second");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        let command = engine.snapshot().command_version;

        engine.play_next_after_end(command + 1);
        assert_eq!(engine.snapshot().track, Some(track_id("1")));
        assert_eq!(engine.queue_snapshot().current_index, Some(0));
        engine.play_next_after_end(command);
        assert_eq!(engine.queue_snapshot().current_index, Some(0));
        engine.stop().expect("stop");
    }

    #[test]
    fn queue_next_and_previous_start_the_selected_tracks() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        engine
            .play_now(queue_track("1"), QualityLevel::High)
            .expect("play first");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        engine
            .insert_track(queue_track("2"), None)
            .expect("queue second");
        engine
            .insert_track(queue_track("3"), None)
            .expect("queue third");

        let next = engine
            .next(QualityLevel::High)
            .expect("next")
            .expect("command");
        wait_until(|| {
            engine.snapshot().command_version == next
                && engine.snapshot().state == PlaybackState::Playing
        });
        assert_eq!(engine.snapshot().track, Some(track_id("2")));

        let previous = engine
            .previous(QualityLevel::High)
            .expect("previous")
            .expect("command");
        wait_until(|| {
            engine.snapshot().command_version == previous
                && engine.snapshot().state == PlaybackState::Playing
        });
        assert_eq!(engine.snapshot().track, Some(track_id("1")));
        assert_eq!(engine.queue_snapshot().current_index, Some(0));
        assert_eq!(
            backend
                .tracks
                .lock()
                .expect("tracks")
                .iter()
                .map(|track| track.native_id.as_str())
                .collect::<Vec<_>>(),
            vec!["1", "2", "1"]
        );
    }

    #[test]
    fn queue_positions_survive_seek_and_stop_without_leaking_into_removed_tracks() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        engine
            .play_now(queue_track("1"), QualityLevel::High)
            .expect("play first");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        engine.seek(500).expect("seek");
        engine.stop().expect("stop");
        assert_eq!(engine.queue_snapshot().position_ms, 500);

        engine
            .play_now(queue_track("2"), QualityLevel::High)
            .expect("play second");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        engine.seek(750).expect("seek second");
        let queue = engine.queue_snapshot();
        let current_id = queue.items[queue.current_index.expect("current")].queue_id;
        let removal = engine.remove_track(current_id).expect("remove current");
        assert!(removal.removed_current);
        assert_eq!(engine.snapshot().state, PlaybackState::Idle);
        let queue = engine.queue_snapshot();
        assert_eq!(
            queue.items[queue.current_index.expect("current")]
                .track
                .id
                .native_id,
            "1"
        );
        assert_eq!(queue.position_ms, 0);
    }

    #[test]
    fn progress_events_are_throttled_and_stop_while_paused() {
        let (engine, backend) = engine();
        backend.output.auto_render.store(false, Ordering::Release);
        let state_events = Arc::new(Mutex::new(Vec::new()));
        let state_event_copy = Arc::clone(&state_events);
        engine.set_event_sink(Arc::new(move |event| {
            state_event_copy
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(event);
        }));
        let progress_events = Arc::new(Mutex::new(Vec::new()));
        let progress_event_copy = Arc::clone(&progress_events);
        engine.set_progress_sink(Arc::new(move |event| {
            progress_event_copy
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push((Instant::now(), event));
        }));
        engine
            .play_track(track(), QualityLevel::High)
            .expect("play");
        wait_until(|| engine.snapshot().state == PlaybackState::Playing);
        for _ in 0..6 {
            thread::sleep(Duration::from_millis(50));
            backend.output.rendered.fetch_add(50, Ordering::AcqRel);
        }

        let playing_version = state_events
            .lock()
            .expect("state events")
            .iter()
            .find(|event| event.payload.state == PlaybackState::Playing)
            .expect("playing event")
            .version;
        let events = progress_events.lock().expect("progress events").clone();
        assert!(
            (2..=5).contains(&events.len()),
            "event count: {}",
            events.len()
        );
        assert!(events
            .windows(2)
            .all(|pair| pair[1].0.duration_since(pair[0].0) >= Duration::from_millis(75)));
        assert!(events
            .iter()
            .map(|(_, event)| event.version)
            .is_sorted_by(|left, right| left < right));
        assert!(events.iter().all(|(_, event)| {
            event.payload.state_version == playing_version
                && event.payload.duration_ms == 2_000
                && event.payload.buffered_ms <= 2_000 - event.payload.position_ms
        }));
        assert!(events
            .windows(2)
            .all(|pair| pair[1].1.payload.position_ms >= pair[0].1.payload.position_ms));
        assert!(events.last().expect("last progress").1.payload.position_ms > 0);

        engine.pause().expect("pause");
        let count = progress_events.lock().expect("progress events").len();
        thread::sleep(Duration::from_millis(150));
        assert_eq!(
            progress_events.lock().expect("progress events").len(),
            count
        );
    }

    #[test]
    fn next_track_prefetch_waits_for_playing_and_follows_queue_changes() {
        let (engine, backend, prefetch) = engine_with_prefetch();
        backend.block_load.store(true, Ordering::Release);
        engine
            .play_now(queue_track("1"), QualityLevel::High)
            .expect("play current");
        engine
            .insert_track(queue_track("2"), None)
            .expect("queue next");
        thread::sleep(Duration::from_millis(30));
        assert!(prefetch.tracks.lock().expect("prefetch tracks").is_empty());
        backend.block_load.store(false, Ordering::Release);
        wait_until(|| !prefetch.tracks.lock().expect("prefetch tracks").is_empty());
        assert_eq!(
            prefetch.tracks.lock().expect("prefetch tracks")[0],
            track_id("2")
        );
        assert_eq!(engine.snapshot().state, PlaybackState::Playing);

        engine
            .insert_track(queue_track("3"), Some(1))
            .expect("insert new next");
        wait_until(|| prefetch.tracks.lock().expect("prefetch tracks").len() >= 2);
        assert_eq!(
            prefetch.tracks.lock().expect("prefetch tracks").last(),
            Some(&track_id("3"))
        );
        assert_eq!(engine.snapshot().state, PlaybackState::Playing);
        engine.stop().expect("stop");
        assert!(prefetch.cancellations.load(Ordering::Acquire) > 0);
    }
}
