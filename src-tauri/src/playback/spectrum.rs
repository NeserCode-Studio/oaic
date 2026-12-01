use std::{
    collections::VecDeque,
    f32::consts::PI,
    sync::{Mutex, MutexGuard},
};

use super::{AudioInfo, PcmChunk};

const BASS_CUTOFF_HZ: f32 = 180.0;
const TREBLE_CUTOFF_HZ: f32 = 4_000.0;
const MIN_LEVEL_DB: f32 = -54.0;
const ATTACK_SECONDS: f32 = 0.045;
const RELEASE_SECONDS: f32 = 0.24;
const MAX_TIMELINE_CHUNKS: usize = 256;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SpectrumBands {
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
}

pub struct SpectrumAnalyzer {
    channels: usize,
    sample_rate_hz: f32,
    bass_alpha: f32,
    treble_alpha: f32,
    states: Vec<ChannelFilterState>,
    bands: SpectrumBands,
}

impl SpectrumAnalyzer {
    pub fn new(info: &AudioInfo) -> Self {
        let sample_rate_hz = info.sample_rate_hz.max(1) as f32;
        Self {
            channels: usize::from(info.channels).max(1),
            sample_rate_hz,
            bass_alpha: one_pole_alpha(BASS_CUTOFF_HZ, sample_rate_hz),
            treble_alpha: one_pole_alpha(TREBLE_CUTOFF_HZ, sample_rate_hz),
            states: vec![ChannelFilterState::default(); usize::from(info.channels).max(1)],
            bands: SpectrumBands::default(),
        }
    }

    pub fn process(&mut self, chunk: &PcmChunk) -> SpectrumBands {
        if chunk.frames == 0 || self.channels == 0 {
            return self.bands;
        }

        let mut bass_energy = 0.0_f64;
        let mut mid_energy = 0.0_f64;
        let mut treble_energy = 0.0_f64;
        let mut frames = 0_usize;

        for frame in chunk.samples.chunks_exact(self.channels) {
            frames += 1;
            for (sample, state) in frame.iter().zip(&mut self.states) {
                let bass = one_pole(*sample, &mut state.bass, self.bass_alpha);
                let upper = one_pole(*sample, &mut state.treble, self.treble_alpha);
                let mid = upper - bass;
                let treble = *sample - upper;
                bass_energy += f64::from(bass) * f64::from(bass);
                mid_energy += f64::from(mid) * f64::from(mid);
                treble_energy += f64::from(treble) * f64::from(treble);
            }
        }

        if frames == 0 {
            return self.bands;
        }
        let sample_count = (frames * self.channels) as f64;
        let instant = SpectrumBands {
            bass: normalize_energy((bass_energy / sample_count).sqrt() as f32),
            mid: normalize_energy((mid_energy / sample_count).sqrt() as f32),
            treble: normalize_energy((treble_energy / sample_count).sqrt() as f32),
        };
        let seconds = frames as f32 / self.sample_rate_hz;
        self.bands.bass = smooth(self.bands.bass, instant.bass, seconds);
        self.bands.mid = smooth(self.bands.mid, instant.mid, seconds);
        self.bands.treble = smooth(self.bands.treble, instant.treble, seconds);
        self.bands
    }
}

#[derive(Default, Clone, Copy)]
struct ChannelFilterState {
    bass: f32,
    treble: f32,
}

#[derive(Clone, Copy)]
struct TimelineBands {
    end_frame: u64,
    bands: SpectrumBands,
}

pub struct SpectrumTimeline {
    chunks: Mutex<VecDeque<TimelineBands>>,
}

impl Default for SpectrumTimeline {
    fn default() -> Self {
        Self {
            chunks: Mutex::new(VecDeque::with_capacity(MAX_TIMELINE_CHUNKS)),
        }
    }
}

impl SpectrumTimeline {
    pub fn reset(&self) {
        self.lock().clear();
    }

    pub fn push(&self, start_frame: u64, frames: usize, bands: SpectrumBands) {
        if frames == 0 {
            return;
        }
        let mut chunks = self.lock();
        if chunks.len() == MAX_TIMELINE_CHUNKS {
            chunks.pop_front();
        }
        chunks.push_back(TimelineBands {
            end_frame: start_frame.saturating_add(frames as u64),
            bands,
        });
    }

    pub fn sample_at(&self, rendered_frame: u64) -> SpectrumBands {
        let mut chunks = self.lock();
        while chunks.len() > 1 && chunks[1].end_frame <= rendered_frame {
            chunks.pop_front();
        }
        chunks
            .front()
            .filter(|bands| bands.end_frame <= rendered_frame)
            .map(|bands| bands.bands)
            .unwrap_or_default()
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<TimelineBands>> {
        self.chunks
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

fn one_pole_alpha(cutoff_hz: f32, sample_rate_hz: f32) -> f32 {
    1.0 - (-2.0 * PI * cutoff_hz / sample_rate_hz).exp()
}

fn one_pole(sample: f32, state: &mut f32, alpha: f32) -> f32 {
    *state += alpha * (sample - *state);
    *state
}

fn normalize_energy(rms: f32) -> f32 {
    if !rms.is_finite() || rms <= 0.0 {
        return 0.0;
    }
    let decibels = 20.0 * rms.log10();
    ((decibels - MIN_LEVEL_DB) / -MIN_LEVEL_DB)
        .clamp(0.0, 1.0)
        .powf(0.72)
}

fn smooth(current: f32, target: f32, seconds: f32) -> f32 {
    let duration = if target > current {
        ATTACK_SECONDS
    } else {
        RELEASE_SECONDS
    };
    let coefficient = 1.0 - (-seconds / duration).exp();
    current + coefficient * (target - current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> AudioInfo {
        AudioInfo {
            format: "synthetic".to_string(),
            codec: "synthetic".to_string(),
            sample_rate_hz: 48_000,
            channels: 1,
            duration_ms: None,
            replay_gain: Default::default(),
        }
    }

    fn tone(frequency_hz: f32) -> PcmChunk {
        let frames = 4_800;
        let samples = (0..frames)
            .map(|frame| (2.0 * PI * frequency_hz * frame as f32 / 48_000.0).sin() * 0.5)
            .collect();
        PcmChunk { samples, frames }
    }

    #[test]
    fn separates_low_and_high_frequency_energy() {
        let info = info();
        let mut bass_analyzer = SpectrumAnalyzer::new(&info);
        let mut bass = SpectrumBands::default();
        for _ in 0..8 {
            bass = bass_analyzer.process(&tone(80.0));
        }

        let mut treble_analyzer = SpectrumAnalyzer::new(&info);
        let mut treble = SpectrumBands::default();
        for _ in 0..8 {
            treble = treble_analyzer.process(&tone(10_000.0));
        }

        assert!(bass.bass > bass.mid);
        assert!(bass.bass > bass.treble);
        assert!(treble.treble > treble.mid);
        assert!(treble.treble > treble.bass);
    }

    #[test]
    fn energy_decays_after_silence() {
        let info = info();
        let mut analyzer = SpectrumAnalyzer::new(&info);
        let mut active = SpectrumBands::default();
        for _ in 0..8 {
            active = analyzer.process(&tone(1_000.0));
        }
        let silence = PcmChunk {
            samples: vec![0.0; 4_800],
            frames: 4_800,
        };
        let mut quiet = active;
        for _ in 0..8 {
            quiet = analyzer.process(&silence);
        }
        assert!(quiet.mid < active.mid * 0.5);
        assert!((0.0..=1.0).contains(&quiet.mid));
    }

    #[test]
    fn timeline_uses_bands_that_have_reached_the_device() {
        let timeline = SpectrumTimeline::default();
        let quiet = SpectrumBands::default();
        let active = SpectrumBands {
            bass: 0.8,
            mid: 0.5,
            treble: 0.2,
        };
        timeline.push(0, 100, quiet);
        timeline.push(100, 100, active);

        assert_eq!(timeline.sample_at(99), quiet);
        assert_eq!(timeline.sample_at(150), quiet);
        assert_eq!(timeline.sample_at(200), active);

        timeline.reset();
        assert_eq!(timeline.sample_at(200), SpectrumBands::default());
    }
}
