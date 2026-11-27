use std::{f32::consts::PI, sync::Mutex};

use serde::{Deserialize, Serialize};

use crate::domain::{AppError, AppErrorKind};

use super::{AudioInfo, PcmChunk};

const MIN_GAIN_DB: f32 = -12.0;
const MAX_GAIN_DB: f32 = 12.0;
const MAX_FADE_DURATION_MS: u32 = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioEffectSettings {
    pub normalization_enabled: bool,
    pub replay_gain_enabled: bool,
    pub equalizer_enabled: bool,
    pub bass_gain_db: f32,
    pub mid_gain_db: f32,
    pub treble_gain_db: f32,
    pub fade_enabled: bool,
    pub fade_duration_ms: u32,
    pub gapless_enabled: bool,
}

impl Default for AudioEffectSettings {
    fn default() -> Self {
        Self {
            normalization_enabled: false,
            replay_gain_enabled: false,
            equalizer_enabled: false,
            bass_gain_db: 0.0,
            mid_gain_db: 0.0,
            treble_gain_db: 0.0,
            fade_enabled: false,
            fade_duration_ms: 500,
            gapless_enabled: false,
        }
    }
}

impl AudioEffectSettings {
    pub fn validate(&self) -> Result<(), AppError> {
        for gain in [self.bass_gain_db, self.mid_gain_db, self.treble_gain_db] {
            if !gain.is_finite() || !(MIN_GAIN_DB..=MAX_GAIN_DB).contains(&gain) {
                return Err(effect_error(
                    AppErrorKind::InvalidInput,
                    "audio_effect_gain_invalid",
                ));
            }
        }
        if self.fade_duration_ms > MAX_FADE_DURATION_MS {
            return Err(effect_error(
                AppErrorKind::InvalidInput,
                "audio_effect_fade_invalid",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ReplayGainInfo {
    pub track_gain_db: Option<f32>,
    pub album_gain_db: Option<f32>,
    pub track_peak: Option<f32>,
    pub album_peak: Option<f32>,
}

#[derive(Debug, Default)]
pub struct SharedAudioEffectSettings {
    settings: Mutex<AudioEffectSettings>,
}

impl SharedAudioEffectSettings {
    pub fn new(settings: AudioEffectSettings) -> Self {
        Self {
            settings: Mutex::new(settings),
        }
    }

    pub fn snapshot(&self) -> AudioEffectSettings {
        self.settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn replace(&self, settings: AudioEffectSettings) {
        *self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = settings;
    }
}

pub struct EffectProcessor {
    settings: AudioEffectSettings,
    sample_rate_hz: u32,
    channels: usize,
    position_frames: u64,
    fade_start_frames: u64,
    duration_frames: Option<u64>,
    replay_gain: f32,
    filters: Vec<[Biquad; 3]>,
    leveler: DynamicLeveler,
}

impl EffectProcessor {
    pub fn new(settings: AudioEffectSettings, info: &AudioInfo, start_at_ms: u64) -> Self {
        let sample_rate_hz = info.sample_rate_hz;
        let channels = usize::from(info.channels);
        let mut processor = Self {
            replay_gain: replay_gain(&settings, &info.replay_gain),
            settings,
            sample_rate_hz,
            channels,
            position_frames: frames_from_ms(start_at_ms, sample_rate_hz),
            fade_start_frames: frames_from_ms(start_at_ms, sample_rate_hz),
            duration_frames: info
                .duration_ms
                .map(|duration| frames_from_ms(duration, sample_rate_hz)),
            filters: Vec::new(),
            leveler: DynamicLeveler::new(sample_rate_hz),
        };
        processor.rebuild_filters();
        processor
    }

    pub fn update_settings(&mut self, settings: AudioEffectSettings, info: &AudioInfo) {
        let equalizer_changed = self.settings.equalizer_enabled != settings.equalizer_enabled
            || self.settings.bass_gain_db != settings.bass_gain_db
            || self.settings.mid_gain_db != settings.mid_gain_db
            || self.settings.treble_gain_db != settings.treble_gain_db;
        if !self.settings.fade_enabled && settings.fade_enabled {
            self.fade_start_frames = self.position_frames;
        }
        self.replay_gain = replay_gain(&settings, &info.replay_gain);
        self.settings = settings;
        if equalizer_changed {
            self.rebuild_filters();
        }
    }

    pub fn process(&mut self, chunk: &mut PcmChunk) {
        let fade_frames = u64::from(self.settings.fade_duration_ms)
            .saturating_mul(u64::from(self.sample_rate_hz))
            / 1_000;
        for frame in chunk.samples.chunks_exact_mut(self.channels) {
            let position = self.position_frames;
            self.position_frames = self.position_frames.saturating_add(1);
            let level = self
                .leveler
                .gain(frame, self.settings.normalization_enabled);
            let fade = fade_factor(
                position,
                self.fade_start_frames,
                self.duration_frames,
                fade_frames,
                self.settings.fade_enabled,
            );
            for (channel, sample) in frame.iter_mut().enumerate() {
                let mut value = *sample * self.replay_gain;
                if self.settings.equalizer_enabled {
                    for filter in &mut self.filters[channel] {
                        value = filter.process(value);
                    }
                }
                value *= level * fade;
                *sample = if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
            }
        }
    }

    fn rebuild_filters(&mut self) {
        self.filters = (0..self.channels)
            .map(|_| {
                [
                    Biquad::low_shelf(self.sample_rate_hz, self.settings.bass_gain_db),
                    Biquad::peaking(self.sample_rate_hz, self.settings.mid_gain_db),
                    Biquad::high_shelf(self.sample_rate_hz, self.settings.treble_gain_db),
                ]
            })
            .collect();
    }
}

fn replay_gain(settings: &AudioEffectSettings, metadata: &ReplayGainInfo) -> f32 {
    if !settings.replay_gain_enabled {
        return 1.0;
    }
    let Some(gain_db) = metadata.track_gain_db.or(metadata.album_gain_db) else {
        return 1.0;
    };
    let gain = 10.0_f32.powf(gain_db / 20.0);
    if let Some(peak) = metadata.track_peak.or(metadata.album_peak) {
        if peak.is_finite() && peak > 0.0 {
            return gain.min(1.0 / peak);
        }
    }
    if gain.is_finite() {
        gain
    } else {
        1.0
    }
}

fn frames_from_ms(milliseconds: u64, sample_rate_hz: u32) -> u64 {
    let frames = u128::from(milliseconds) * u128::from(sample_rate_hz) / 1_000;
    u64::try_from(frames).unwrap_or(u64::MAX)
}

fn fade_factor(
    position: u64,
    fade_start: u64,
    duration: Option<u64>,
    fade_frames: u64,
    enabled: bool,
) -> f32 {
    if !enabled || fade_frames == 0 {
        return 1.0;
    }
    let fade_in = position.saturating_sub(fade_start) as f32 / fade_frames as f32;
    let fade_out = duration
        .map(|duration| duration.saturating_sub(position) as f32 / fade_frames as f32)
        .unwrap_or(1.0);
    fade_in.min(fade_out).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn low_shelf(sample_rate_hz: u32, gain_db: f32) -> Self {
        Self::shelf(sample_rate_hz, 120.0, gain_db, false)
    }

    fn high_shelf(sample_rate_hz: u32, gain_db: f32) -> Self {
        Self::shelf(sample_rate_hz, 8_000.0, gain_db, true)
    }

    fn shelf(sample_rate_hz: u32, frequency: f32, gain_db: f32, high: bool) -> Self {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let omega = 2.0 * PI * frequency / sample_rate_hz as f32;
        let (sin, cos) = omega.sin_cos();
        let alpha = sin / 2.0 * (2.0_f32).sqrt();
        let root = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = if high {
            (
                a * ((a + 1.0) + (a - 1.0) * cos + root),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                a * ((a + 1.0) + (a - 1.0) * cos - root),
                (a + 1.0) - (a - 1.0) * cos + root,
                2.0 * ((a - 1.0) - (a + 1.0) * cos),
                (a + 1.0) - (a - 1.0) * cos - root,
            )
        } else {
            (
                a * ((a + 1.0) - (a - 1.0) * cos + root),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                a * ((a + 1.0) - (a - 1.0) * cos - root),
                (a + 1.0) + (a - 1.0) * cos + root,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                (a + 1.0) + (a - 1.0) * cos - root,
            )
        };
        Self::new(b0, b1, b2, a0, a1, a2)
    }

    fn peaking(sample_rate_hz: u32, gain_db: f32) -> Self {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let omega = 2.0 * PI * 1_000.0 / sample_rate_hz as f32;
        let (sin, cos) = omega.sin_cos();
        let alpha = sin / (2.0 * 0.707);
        Self::new(
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        )
    }

    fn new(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let output = self.b0 * input + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = input;
        self.y2 = self.y1;
        self.y1 = output;
        output
    }
}

struct DynamicLeveler {
    gain: f32,
    attack: f32,
    release: f32,
}

impl DynamicLeveler {
    fn new(sample_rate_hz: u32) -> Self {
        Self {
            gain: 1.0,
            attack: smoothing(sample_rate_hz, 10.0),
            release: smoothing(sample_rate_hz, 200.0),
        }
    }

    fn gain(&mut self, frame: &[f32], enabled: bool) -> f32 {
        if !enabled {
            self.gain = 1.0;
            return 1.0;
        }
        let square_sum = frame
            .iter()
            .map(|sample| f64::from(*sample) * f64::from(*sample))
            .sum::<f64>();
        let rms = (square_sum / frame.len() as f64).sqrt() as f32;
        let threshold_db = -18.0_f32;
        let input_db = 20.0 * rms.max(1.0e-6).log10();
        let target = if input_db > threshold_db {
            let output_db = threshold_db + (input_db - threshold_db) / 4.0;
            10.0_f32.powf((output_db - input_db) / 20.0)
        } else {
            1.0
        };
        let coefficient = if target < self.gain {
            self.attack
        } else {
            self.release
        };
        self.gain += coefficient * (target - self.gain);
        self.gain
    }
}

fn smoothing(sample_rate_hz: u32, milliseconds: f32) -> f32 {
    1.0 - (-1.0 / (sample_rate_hz as f32 * milliseconds / 1_000.0)).exp()
}

fn effect_error(kind: AppErrorKind, code: &str) -> AppError {
    let mut error = AppError::new(kind, code, "audio effect settings are invalid");
    error.retryable = false;
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(duration_ms: Option<u64>, replay_gain: ReplayGainInfo) -> AudioInfo {
        AudioInfo {
            format: "synthetic".to_string(),
            codec: "synthetic".to_string(),
            sample_rate_hz: 1_000,
            channels: 1,
            duration_ms,
            replay_gain,
        }
    }

    fn chunk(samples: Vec<f32>) -> PcmChunk {
        let frames = samples.len();
        PcmChunk { samples, frames }
    }

    #[test]
    fn neutral_settings_preserve_pcm() {
        let mut processor = EffectProcessor::new(
            AudioEffectSettings::default(),
            &info(None, ReplayGainInfo::default()),
            0,
        );
        let mut pcm = chunk(vec![-0.5, 0.0, 0.5]);
        processor.process(&mut pcm);
        assert_eq!(pcm.samples, vec![-0.5, 0.0, 0.5]);
    }

    #[test]
    fn replay_gain_uses_decibels_and_peak_headroom() {
        let settings = AudioEffectSettings {
            replay_gain_enabled: true,
            ..AudioEffectSettings::default()
        };
        let metadata = ReplayGainInfo {
            track_gain_db: Some(-6.020_6),
            track_peak: Some(0.5),
            ..ReplayGainInfo::default()
        };
        let mut processor = EffectProcessor::new(settings.clone(), &info(None, metadata), 0);
        let mut pcm = chunk(vec![0.8]);
        processor.process(&mut pcm);
        assert!((pcm.samples[0] - 0.4).abs() < 0.000_1);

        let metadata = ReplayGainInfo {
            track_gain_db: Some(6.0),
            track_peak: Some(0.75),
            ..ReplayGainInfo::default()
        };
        let mut processor = EffectProcessor::new(settings, &info(None, metadata), 0);
        let mut pcm = chunk(vec![0.75]);
        processor.process(&mut pcm);
        assert!(pcm.samples[0] <= 1.0);
    }

    #[test]
    fn missing_replay_gain_does_not_change_gain() {
        let settings = AudioEffectSettings {
            replay_gain_enabled: true,
            ..AudioEffectSettings::default()
        };
        let mut processor =
            EffectProcessor::new(settings, &info(None, ReplayGainInfo::default()), 0);
        let mut pcm = chunk(vec![0.25]);
        processor.process(&mut pcm);
        assert_eq!(pcm.samples, vec![0.25]);
    }

    #[test]
    fn equalizer_changes_enabled_bands() {
        let settings = AudioEffectSettings {
            equalizer_enabled: true,
            bass_gain_db: 12.0,
            ..AudioEffectSettings::default()
        };
        let mut processor =
            EffectProcessor::new(settings, &info(None, ReplayGainInfo::default()), 0);
        let mut pcm = chunk(vec![0.25; 32]);
        processor.process(&mut pcm);
        assert!(pcm.samples.iter().any(|sample| *sample > 0.250_1));
    }

    #[test]
    fn fade_uses_absolute_position_and_restarts_after_seek() {
        let settings = AudioEffectSettings {
            fade_enabled: true,
            fade_duration_ms: 100,
            ..AudioEffectSettings::default()
        };
        let info = info(Some(1_000), ReplayGainInfo::default());
        let mut processor = EffectProcessor::new(settings.clone(), &info, 0);
        let mut pcm = chunk(vec![1.0; 1_000]);
        processor.process(&mut pcm);
        assert_eq!(pcm.samples[0], 0.0);
        assert!((pcm.samples[50] - 0.5).abs() < 0.001);
        assert!(pcm.samples[999] <= 0.011);

        let mut seeked = EffectProcessor::new(settings, &info, 500);
        let mut pcm = chunk(vec![1.0; 51]);
        seeked.process(&mut pcm);
        assert_eq!(pcm.samples[0], 0.0);
        assert!((pcm.samples[50] - 0.5).abs() < 0.001);
    }

    #[test]
    fn enabling_fade_during_playback_starts_at_the_current_position() {
        let info = info(None, ReplayGainInfo::default());
        let mut processor = EffectProcessor::new(AudioEffectSettings::default(), &info, 0);
        let mut before = chunk(vec![1.0; 20]);
        processor.process(&mut before);
        assert!(before.samples.iter().all(|sample| *sample == 1.0));

        processor.update_settings(
            AudioEffectSettings {
                fade_enabled: true,
                fade_duration_ms: 100,
                ..AudioEffectSettings::default()
            },
            &info,
        );
        let mut after = chunk(vec![1.0; 100]);
        processor.process(&mut after);
        assert_eq!(after.samples[0], 0.0);
        assert!((after.samples[50] - 0.5).abs() < 0.001);
    }

    #[test]
    fn dynamic_level_control_reduces_loud_signals_without_boosting_quiet_ones() {
        let settings = AudioEffectSettings {
            normalization_enabled: true,
            ..AudioEffectSettings::default()
        };
        let info = info(None, ReplayGainInfo::default());
        let mut processor = EffectProcessor::new(settings.clone(), &info, 0);
        let mut loud = chunk(vec![0.8; 200]);
        processor.process(&mut loud);
        assert!(loud.samples[199] < 0.8);
        assert!(loud.samples[199] > 0.0);

        let mut processor = EffectProcessor::new(settings, &info, 0);
        let mut quiet = chunk(vec![0.01; 200]);
        processor.process(&mut quiet);
        assert_eq!(quiet.samples, vec![0.01; 200]);
    }

    #[test]
    fn validates_gain_and_fade_bounds() {
        for settings in [
            AudioEffectSettings {
                bass_gain_db: f32::NAN,
                ..AudioEffectSettings::default()
            },
            AudioEffectSettings {
                mid_gain_db: 13.0,
                ..AudioEffectSettings::default()
            },
            AudioEffectSettings {
                fade_duration_ms: 10_001,
                ..AudioEffectSettings::default()
            },
        ] {
            assert!(settings.validate().is_err());
        }
    }
}
