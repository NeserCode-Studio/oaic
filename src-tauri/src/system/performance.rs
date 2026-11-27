use std::time::{Duration, Instant};

use crate::{
    diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger},
    domain::events::PlaybackState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackLatencyKind {
    Start,
    Resume,
    Seek,
}

impl PlaybackLatencyKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Resume => "resume",
            Self::Seek => "seek",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackLatencySample {
    pub kind: PlaybackLatencyKind,
    pub elapsed: Duration,
}

#[derive(Debug, Default)]
pub struct PlaybackLatencyTracker {
    last_state: Option<PlaybackState>,
    pending: Option<(PlaybackLatencyKind, Instant)>,
}

impl PlaybackLatencyTracker {
    pub fn observe(&mut self, state: PlaybackState, now: Instant) -> Option<PlaybackLatencySample> {
        let previous = self.last_state.replace(state);
        match state {
            PlaybackState::Resolving => {
                if previous != Some(PlaybackState::Resolving) {
                    self.pending = Some((PlaybackLatencyKind::Start, now));
                }
            }
            PlaybackState::Buffering => {
                if self.pending.is_none() {
                    let kind = match previous {
                        Some(PlaybackState::Playing) => PlaybackLatencyKind::Seek,
                        Some(PlaybackState::Paused) => PlaybackLatencyKind::Resume,
                        Some(PlaybackState::Resolving) | None => PlaybackLatencyKind::Start,
                        _ => PlaybackLatencyKind::Resume,
                    };
                    self.pending = Some((kind, now));
                }
            }
            PlaybackState::Playing => {
                if let Some((kind, started)) = self.pending.take() {
                    return Some(PlaybackLatencySample {
                        kind,
                        elapsed: now.saturating_duration_since(started),
                    });
                }
            }
            PlaybackState::Idle
            | PlaybackState::Paused
            | PlaybackState::Stopping
            | PlaybackState::Ended
            | PlaybackState::Error => self.pending = None,
        }
        None
    }
}

#[derive(Debug)]
pub struct StartupProfiler {
    started: Instant,
    last_mark: Instant,
}

impl StartupProfiler {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last_mark: now,
        }
    }

    fn mark(&mut self) -> (Duration, Duration) {
        let now = Instant::now();
        let stage = now.saturating_duration_since(self.last_mark);
        let total = now.saturating_duration_since(self.started);
        self.last_mark = now;
        (stage, total)
    }

    fn total(&self) -> Duration {
        self.started.elapsed()
    }
}

impl Default for StartupProfiler {
    fn default() -> Self {
        Self::new()
    }
}

pub fn log_startup_stage(logger: &RuntimeLogger, profiler: &mut StartupProfiler, stage: &str) {
    let (stage_elapsed, total_elapsed) = profiler.mark();
    let mut record = LogRecord::new(
        LogLevel::Info,
        "app.startup",
        format!(
            "startup stage completed: {stage}; stage_ms={}; total_ms={}",
            duration_ms(stage_elapsed),
            duration_ms(total_elapsed)
        ),
    );
    record.latency_ms = Some(duration_ms(stage_elapsed));
    let _ = logger.record(record);
}

pub fn log_startup_complete(logger: &RuntimeLogger, profiler: &StartupProfiler) {
    let elapsed_ms = duration_ms(profiler.total());
    let mut record = LogRecord::new(
        LogLevel::Info,
        "app.startup",
        format!("startup setup completed; total_ms={elapsed_ms}"),
    );
    record.latency_ms = Some(elapsed_ms);
    let _ = logger.record(record);
}

pub fn log_playback_latency(logger: &RuntimeLogger, sample: PlaybackLatencySample) {
    let elapsed_ms = duration_ms(sample.elapsed);
    let mut record = LogRecord::new(
        LogLevel::Info,
        "playback.performance",
        format!(
            "playback became ready: kind={}; elapsed_ms={elapsed_ms}",
            sample.kind.as_str()
        ),
    );
    record.latency_ms = Some(elapsed_ms);
    let _ = logger.record(record);
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_initial_playback_until_the_playing_state() {
        let base = Instant::now();
        let mut tracker = PlaybackLatencyTracker::default();

        assert_eq!(tracker.observe(PlaybackState::Resolving, base), None);
        assert_eq!(
            tracker.observe(PlaybackState::Buffering, base + Duration::from_millis(20)),
            None
        );
        assert_eq!(
            tracker.observe(PlaybackState::Playing, base + Duration::from_millis(75)),
            Some(PlaybackLatencySample {
                kind: PlaybackLatencyKind::Start,
                elapsed: Duration::from_millis(75),
            })
        );
    }

    #[test]
    fn distinguishes_resume_and_seek_buffering() {
        let base = Instant::now();
        let mut resume = PlaybackLatencyTracker::default();
        resume.observe(PlaybackState::Paused, base);
        resume.observe(PlaybackState::Buffering, base + Duration::from_millis(10));
        assert_eq!(
            resume
                .observe(PlaybackState::Playing, base + Duration::from_millis(30))
                .expect("resume sample")
                .kind,
            PlaybackLatencyKind::Resume
        );

        let mut seek = PlaybackLatencyTracker::default();
        seek.observe(PlaybackState::Playing, base);
        seek.observe(PlaybackState::Buffering, base + Duration::from_millis(10));
        assert_eq!(
            seek.observe(PlaybackState::Playing, base + Duration::from_millis(40))
                .expect("seek sample")
                .kind,
            PlaybackLatencyKind::Seek
        );
    }

    #[test]
    fn terminal_states_clear_pending_latency() {
        let base = Instant::now();
        let mut tracker = PlaybackLatencyTracker::default();

        tracker.observe(PlaybackState::Resolving, base);
        tracker.observe(PlaybackState::Error, base + Duration::from_millis(5));
        assert_eq!(
            tracker.observe(PlaybackState::Playing, base + Duration::from_millis(10)),
            None
        );
    }
}
