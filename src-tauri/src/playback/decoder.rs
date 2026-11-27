use std::fs::File;

use symphonia::core::{
    codecs::audio::{AudioDecoder as SymphoniaAudioDecoder, AudioDecoderOptions},
    errors::Error as SymphoniaError,
    formats::{probe::Hint, FormatOptions, FormatReader, SeekMode, SeekTo, TrackType},
    io::MediaSourceStream,
    meta::MetadataOptions,
    units::{Time, TimeBase},
};

use crate::{
    domain::{AppError, AppErrorKind, MusicSource},
    providers::media_fetch::FetchedMedia,
};

use super::{cache::CachedAudio, effects::ReplayGainInfo};

#[derive(Debug, Clone, PartialEq)]
pub struct AudioInfo {
    pub format: String,
    pub codec: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub duration_ms: Option<u64>,
    pub replay_gain: ReplayGainInfo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PcmChunk {
    pub samples: Vec<f32>,
    pub frames: usize,
}

pub trait AudioDecode: Send {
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

pub struct AudioDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymphoniaAudioDecoder>,
    _media: Box<dyn Send>,
    track_id: u32,
    info: AudioInfo,
    source: MusicSource,
    time_base: TimeBase,
    skip_frames: u64,
    finished: bool,
}

impl AudioDecoder {
    pub fn open(media: FetchedMedia) -> Result<Self, AppError> {
        let source = media.track_id().source;
        let path = media.path().to_path_buf();
        Self::open_owned(media, &path, source)
    }

    pub fn open_cached(media: CachedAudio) -> Result<Self, AppError> {
        let source = media.track_id().source;
        let path = media.path().to_path_buf();
        Self::open_owned(media, &path, source)
    }

    fn open_owned(
        media: impl Send + 'static,
        path: &std::path::Path,
        source: MusicSource,
    ) -> Result<Self, AppError> {
        let file = File::open(path).map_err(|_| open_error(source))?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut format = symphonia::default::get_probe()
            .probe(
                &Hint::new(),
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|error| probe_error(source, error))?;
        let replay_gain = replay_gain(&mut format);
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| playback_error(source, "playback_audio_track_missing"))?;
        let track_id = track.id;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .cloned()
            .ok_or_else(|| playback_error(source, "playback_audio_spec_missing"))?;
        let sample_rate_hz = params
            .sample_rate
            .filter(|rate| *rate > 0)
            .ok_or_else(|| playback_error(source, "playback_audio_spec_missing"))?;
        let channels = params
            .channels
            .as_ref()
            .map(|channels| channels.count())
            .filter(|channels| *channels > 0)
            .and_then(|channels| u16::try_from(channels).ok())
            .ok_or_else(|| playback_error(source, "playback_audio_spec_missing"))?;
        let time_base = track
            .time_base
            .or_else(|| TimeBase::try_from_recip(sample_rate_hz))
            .ok_or_else(|| playback_error(source, "playback_audio_spec_missing"))?;
        let duration_ms = track
            .time_base
            .and_then(|time_base| {
                track
                    .duration
                    .and_then(|duration| time_base.calc_duration(duration))
            })
            .and_then(|time| u64::try_from(time.as_millis()).ok())
            .or_else(|| {
                track.num_frames.map(|frames| {
                    u64::try_from((u128::from(frames) * 1_000) / u128::from(sample_rate_hz))
                        .unwrap_or(u64::MAX)
                })
            });
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|error| decoder_error(source, error))?;
        let codec = decoder.codec_info().short_name.to_string();
        let format_name = format.format_info().short_name.to_string();
        Ok(Self {
            format,
            decoder,
            _media: Box::new(media),
            track_id,
            info: AudioInfo {
                format: format_name,
                codec,
                sample_rate_hz,
                channels,
                duration_ms,
                replay_gain,
            },
            source,
            time_base,
            skip_frames: 0,
            finished: false,
        })
    }

    pub fn info(&self) -> &AudioInfo {
        &self.info
    }

    pub fn seek(&mut self, position_ms: u64) -> Result<(), AppError> {
        if self
            .info
            .duration_ms
            .is_some_and(|duration| position_ms > duration)
        {
            return Err(playback_error(self.source, "playback_seek_out_of_range"));
        }
        let time = Time::try_from_nanos_u128(u128::from(position_ms) * 1_000_000)
            .ok_or_else(|| playback_error(self.source, "playback_seek_out_of_range"))?;
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|_| playback_error(self.source, "playback_seek_failed"))?;
        self.decoder.reset();
        self.finished = false;
        let actual_ms = self
            .time_base
            .calc_time(seeked.actual_ts)
            .and_then(|time| u64::try_from(time.as_millis()).ok())
            .unwrap_or(0);
        let skip_ms = position_ms.saturating_sub(actual_ms);
        self.skip_frames =
            u64::try_from((u128::from(skip_ms) * u128::from(self.info.sample_rate_hz)) / 1_000)
                .unwrap_or(u64::MAX);
        Ok(())
    }

    pub fn next_chunk(&mut self) -> Result<Option<PcmChunk>, AppError> {
        if self.finished {
            return Ok(None);
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.finished = true;
                    return Ok(None);
                }
                Err(error) => return Err(demux_error(self.source, error)),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let decoded = self
                .decoder
                .decode(&packet)
                .map_err(|error| decode_error(self.source, error))?;
            let spec = decoded.spec();
            let channels = spec.channels().count();
            if spec.rate() != self.info.sample_rate_hz
                || u16::try_from(channels).ok() != Some(self.info.channels)
            {
                return Err(playback_error(self.source, "playback_audio_spec_changed"));
            }
            let frames = decoded.frames();
            if frames == 0 {
                continue;
            }
            let mut samples = Vec::new();
            decoded.copy_to_vec_interleaved(&mut samples);
            if self.skip_frames > 0 {
                let skipped = self.skip_frames.min(frames as u64) as usize;
                self.skip_frames -= skipped as u64;
                let sample_offset = skipped * channels;
                samples.drain(..sample_offset);
                let remaining_frames = frames - skipped;
                if remaining_frames == 0 {
                    continue;
                }
                return Ok(Some(PcmChunk {
                    samples,
                    frames: remaining_frames,
                }));
            }
            return Ok(Some(PcmChunk { samples, frames }));
        }
    }
}

fn replay_gain(format: &mut Box<dyn FormatReader>) -> ReplayGainInfo {
    let metadata = format.metadata();
    let Some(revision) = metadata.current() else {
        return ReplayGainInfo::default();
    };
    let mut result = ReplayGainInfo::default();
    for tag in &revision.media.tags {
        let key = tag.raw.key.to_ascii_uppercase();
        let value = tag.raw.value.to_string();
        if key.ends_with("REPLAYGAIN_TRACK_GAIN") {
            result.track_gain_db = parse_gain(&value);
        } else if key.ends_with("REPLAYGAIN_ALBUM_GAIN") {
            result.album_gain_db = parse_gain(&value);
        } else if key.ends_with("REPLAYGAIN_TRACK_PEAK") {
            result.track_peak = parse_peak(&value);
        } else if key.ends_with("REPLAYGAIN_ALBUM_PEAK") {
            result.album_peak = parse_peak(&value);
        }
    }
    result
}

fn parse_gain(value: &str) -> Option<f32> {
    let value = value.trim().to_ascii_lowercase();
    value
        .strip_suffix("db")
        .unwrap_or(&value)
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|gain| gain.is_finite() && (-60.0..=24.0).contains(gain))
}

fn parse_peak(value: &str) -> Option<f32> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|peak| peak.is_finite() && *peak > 0.0 && *peak <= 16.0)
}

fn open_error(source: MusicSource) -> AppError {
    playback_error(source, "playback_media_open_failed")
}

fn probe_error(source: MusicSource, error: SymphoniaError) -> AppError {
    let code = match error {
        SymphoniaError::Unsupported(_) => "playback_format_unsupported",
        SymphoniaError::IoError(_) => "playback_media_read_failed",
        _ => "playback_probe_failed",
    };
    playback_error(source, code)
}

fn decoder_error(source: MusicSource, error: SymphoniaError) -> AppError {
    let code = match error {
        SymphoniaError::Unsupported(_) => "playback_codec_unsupported",
        _ => "playback_decoder_init_failed",
    };
    playback_error(source, code)
}

fn demux_error(source: MusicSource, error: SymphoniaError) -> AppError {
    let code = match error {
        SymphoniaError::IoError(_) => "playback_media_read_failed",
        SymphoniaError::ResetRequired => "playback_decoder_reset_required",
        _ => "playback_demux_failed",
    };
    playback_error(source, code)
}

fn decode_error(source: MusicSource, error: SymphoniaError) -> AppError {
    let code = match error {
        SymphoniaError::DecodeError(_) => "playback_decode_failed",
        SymphoniaError::IoError(_) => "playback_media_read_failed",
        SymphoniaError::ResetRequired => "playback_decoder_reset_required",
        _ => "playback_decode_failed",
    };
    playback_error(source, code)
}

fn playback_error(source: MusicSource, code: &str) -> AppError {
    let mut error = AppError::new(AppErrorKind::Playback, code, "audio decoding failed");
    error.provider = Some(source);
    error.retryable = false;
    error
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::*;
    use crate::domain::SourceTrackId;

    static TEST_DIRECTORY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    struct TestFile(PathBuf);

    impl TestFile {
        fn new(name: &str, bytes: &[u8]) -> Self {
            let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("project root")
                .join(".agent/tmp/playback-decoder-tests")
                .join(format!(
                    "{}-{}",
                    std::process::id(),
                    TEST_DIRECTORY_SEQUENCE.fetch_add(1, Ordering::Relaxed)
                ));
            fs::create_dir_all(&directory).expect("create decoder test directory");
            let path = directory.join(name);
            fs::write(&path, bytes).expect("write decoder test media");
            Self(path)
        }
    }

    impl Drop for TestFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
            if let Some(parent) = self.0.parent() {
                let _ = fs::remove_dir(parent);
            }
        }
    }

    fn wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
        let data_len = u32::try_from(size_of_val(samples)).expect("WAV data length");
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16_u32.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend_from_slice(&(channels * 2).to_le_bytes());
        bytes.extend_from_slice(&16_u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        bytes
    }

    fn fetched(file: &TestFile, source: MusicSource) -> FetchedMedia {
        let id = SourceTrackId::new(source, "decoder-test").expect("decoder test track ID");
        FetchedMedia::from_path_for_test(id, file.0.clone())
    }

    #[test]
    fn detects_wav_and_decodes_interleaved_f32_samples() {
        let file = TestFile::new(
            "stereo.wav",
            &wav(&[0, i16::MAX, i16::MIN, 0, 16_384, -16_384], 8_000, 2),
        );
        let mut decoder =
            AudioDecoder::open(fetched(&file, MusicSource::Netease)).expect("open WAV");
        assert_eq!(decoder.info().format, "wave");
        assert_eq!(decoder.info().codec, "pcm_s16le");
        assert_eq!(decoder.info().sample_rate_hz, 8_000);
        assert_eq!(decoder.info().channels, 2);
        assert_eq!(decoder.info().duration_ms, Some(0));

        let chunk = decoder
            .next_chunk()
            .expect("decode WAV")
            .expect("PCM chunk");
        assert_eq!(chunk.frames, 3);
        assert_eq!(chunk.samples.len(), 6);
        assert_eq!(chunk.samples[0], 0.0);
        assert!((chunk.samples[1] - 1.0).abs() < 0.000_1);
        assert!((chunk.samples[2] + 1.0).abs() < 0.000_1);
        assert!((chunk.samples[4] - 0.5).abs() < 0.000_1);
        assert!(decoder.next_chunk().expect("finish WAV").is_none());
        assert!(decoder.next_chunk().expect("remain finished").is_none());
    }

    #[test]
    fn reports_duration_from_wav_metadata() {
        let file = TestFile::new("mono.wav", &wav(&[0; 8_000], 8_000, 1));
        let decoder = AudioDecoder::open(fetched(&file, MusicSource::Qq)).expect("open WAV");
        assert_eq!(decoder.info().duration_ms, Some(1_000));
    }

    #[test]
    fn seeks_wav_and_discards_frames_up_to_the_requested_position() {
        let file = TestFile::new("seek.wav", &wav(&[0; 8_000], 8_000, 1));
        let mut decoder =
            AudioDecoder::open(fetched(&file, MusicSource::Netease)).expect("open WAV");
        decoder.seek(500).expect("seek WAV");
        let mut remaining_frames = 0;
        while let Some(chunk) = decoder.next_chunk().expect("decode seeked WAV") {
            remaining_frames += chunk.frames;
        }
        assert_eq!(remaining_frames, 4_000);
        let error = decoder.seek(1_001).expect_err("seek beyond duration");
        assert_eq!(error.code, "playback_seek_out_of_range");
    }

    #[test]
    fn rejects_unknown_and_empty_media_without_exposing_paths() {
        for (name, bytes) in [("invalid.bin", b"not audio".as_slice()), ("empty.bin", b"")] {
            let file = TestFile::new(name, bytes);
            let error = AudioDecoder::open(fetched(&file, MusicSource::Netease))
                .err()
                .expect("invalid media must fail");
            assert_eq!(error.kind, AppErrorKind::Playback);
            assert!(!error.retryable);
            assert!(!error.message.contains("invalid.bin"));
            assert!(!error.message.contains(".agent"));
        }
    }

    #[test]
    fn rejects_a_container_without_audio_samples() {
        let file = TestFile::new("empty.wav", &wav(&[], 8_000, 1));
        let mut decoder =
            AudioDecoder::open(fetched(&file, MusicSource::Netease)).expect("open WAV");
        assert_eq!(decoder.info().duration_ms, Some(0));
        assert!(decoder.next_chunk().expect("empty WAV EOF").is_none());
    }

    #[test]
    fn parses_replay_gain_text_without_accepting_invalid_values() {
        assert!((parse_gain("-6.02 dB").expect("gain") + 6.02).abs() < 0.000_1);
        assert!(parse_gain("unknown").is_none());
        assert!(parse_gain("100 dB").is_none());
        assert!((parse_peak("0.9886").expect("peak") - 0.9886).abs() < 0.000_1);
        assert!(parse_peak("-1").is_none());
    }
}
