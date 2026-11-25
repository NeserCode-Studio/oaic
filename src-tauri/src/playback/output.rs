use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender, TryRecvError, TrySendError},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedStreamConfig,
};

use crate::{
    domain::{AppError, AppErrorKind},
    providers::CancellationToken,
};

use super::{AudioInfo, PcmChunk};

const PCM_QUEUE_CAPACITY: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioOutputConfig {
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub sample_format: SampleFormat,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OutputStats {
    pub rendered_frames: u64,
    pub underrun_frames: u64,
    pub underrun_events: u64,
}

#[derive(Default)]
struct SharedOutputStats {
    rendered_frames: AtomicU64,
    underrun_frames: AtomicU64,
    underrun_events: AtomicU64,
}

impl SharedOutputStats {
    fn snapshot(&self) -> OutputStats {
        OutputStats {
            rendered_frames: self.rendered_frames.load(Ordering::Relaxed),
            underrun_frames: self.underrun_frames.load(Ordering::Relaxed),
            underrun_events: self.underrun_events.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone)]
pub struct PcmOutputSender {
    channels: u16,
    sender: SyncSender<QueuedPcmChunk>,
    recycled: Arc<Mutex<Receiver<PcmChunk>>>,
    generation: Arc<AtomicU64>,
}

struct QueuedPcmChunk {
    chunk: PcmChunk,
    generation: u64,
}

impl PcmOutputSender {
    /// Blocks only the decoding producer when the bounded queue is full.
    pub fn send(&self, chunk: PcmChunk) -> Result<(), AppError> {
        self.validate(&chunk)?;
        let chunk = self.reuse_buffer(chunk);
        self.sender
            .send(QueuedPcmChunk {
                chunk,
                generation: self.generation.load(Ordering::Acquire),
            })
            .map_err(|_| output_error("playback_output_closed"))
    }

    pub fn send_cancellable(
        &self,
        chunk: PcmChunk,
        cancellation: &CancellationToken,
    ) -> Result<(), AppError> {
        self.send_interruptible(chunk, cancellation, None)
    }

    pub fn send_interruptible(
        &self,
        chunk: PcmChunk,
        cancellation: &CancellationToken,
        seek_interrupt: Option<&CancellationToken>,
    ) -> Result<(), AppError> {
        self.validate(&chunk)?;
        let mut chunk = self.reuse_buffer(chunk);
        loop {
            if cancellation.is_cancelled()
                || seek_interrupt.is_some_and(CancellationToken::is_cancelled)
            {
                return Err(output_cancelled());
            }
            let queued = QueuedPcmChunk {
                chunk,
                generation: self.generation.load(Ordering::Acquire),
            };
            match self.sender.try_send(queued) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Full(returned)) => {
                    chunk = returned.chunk;
                    thread::sleep(Duration::from_millis(2));
                }
                Err(TrySendError::Disconnected(_)) => {
                    return Err(output_error("playback_output_closed"));
                }
            }
        }
    }

    fn validate(&self, chunk: &PcmChunk) -> Result<(), AppError> {
        let expected_samples = usize::from(self.channels)
            .checked_mul(chunk.frames)
            .ok_or_else(|| output_error("playback_output_chunk_invalid"))?;
        if chunk.frames == 0 || chunk.samples.len() != expected_samples {
            return Err(output_error("playback_output_chunk_invalid"));
        }
        Ok(())
    }

    fn reuse_buffer(&self, mut chunk: PcmChunk) -> PcmChunk {
        let recycled = self
            .recycled
            .try_lock()
            .ok()
            .and_then(|receiver| receiver.try_recv().ok());
        let Some(mut reused) = recycled else {
            return chunk;
        };
        reused.samples.clear();
        reused.samples.extend_from_slice(&chunk.samples);
        reused.frames = chunk.frames;
        chunk.samples.clear();
        reused
    }
}

pub struct AudioOutput {
    stream: Stream,
    sender: PcmOutputSender,
    config: AudioOutputConfig,
    stats: Arc<SharedOutputStats>,
    generation: Arc<AtomicU64>,
    stream_failed: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
}

impl AudioOutput {
    pub fn new(info: &AudioInfo) -> Result<Self, AppError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| output_error("playback_output_device_missing"))?;
        Self::with_device(info, &device)
    }

    fn with_device(info: &AudioInfo, device: &Device) -> Result<Self, AppError> {
        let supported = select_config(device, info)?;
        let config = AudioOutputConfig {
            sample_rate_hz: supported.sample_rate(),
            channels: supported.channels(),
            sample_format: supported.sample_format(),
        };
        let (sender, receiver) = sync_channel(PCM_QUEUE_CAPACITY);
        let (recycled_sender, recycled_receiver) = sync_channel(PCM_QUEUE_CAPACITY + 1);
        let stats = Arc::new(SharedOutputStats::default());
        let generation = Arc::new(AtomicU64::new(1));
        let volume = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
        let reader = PcmCallbackReader {
            receiver,
            recycled: recycled_sender,
            current: None,
            current_offset: 0,
            channels: config.channels,
            stats: Arc::clone(&stats),
            generation: Arc::clone(&generation),
            volume: Arc::clone(&volume),
        };
        let stream_failed = Arc::new(AtomicBool::new(false));
        let stream = build_stream(
            device,
            supported.into(),
            reader,
            config.sample_format,
            Arc::clone(&stream_failed),
        )?;
        Ok(Self {
            stream,
            sender: PcmOutputSender {
                channels: config.channels,
                sender,
                recycled: Arc::new(Mutex::new(recycled_receiver)),
                generation: Arc::clone(&generation),
            },
            config,
            stats,
            generation,
            stream_failed,
            volume,
        })
    }

    pub fn config(&self) -> AudioOutputConfig {
        self.config
    }

    pub fn sender(&self) -> PcmOutputSender {
        self.sender.clone()
    }

    pub fn stats(&self) -> OutputStats {
        self.stats.snapshot()
    }

    pub fn stream_failed(&self) -> bool {
        self.stream_failed.load(Ordering::Acquire)
    }

    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.volume.store(volume.to_bits(), Ordering::Release);
    }

    pub fn play(&self) -> Result<(), AppError> {
        self.stream
            .play()
            .map_err(|_| output_error("playback_output_start_failed"))
    }

    pub fn pause(&self) -> Result<(), AppError> {
        self.stream
            .pause()
            .map_err(|_| output_error("playback_output_pause_failed"))
    }

    pub fn flush(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.stats.rendered_frames.store(0, Ordering::Release);
    }
}

struct PcmCallbackReader {
    receiver: Receiver<QueuedPcmChunk>,
    recycled: SyncSender<PcmChunk>,
    current: Option<QueuedPcmChunk>,
    current_offset: usize,
    channels: u16,
    stats: Arc<SharedOutputStats>,
    generation: Arc<AtomicU64>,
    volume: Arc<AtomicU32>,
}

impl PcmCallbackReader {
    fn fill<T>(&mut self, output: &mut [T])
    where
        T: SizedSample + FromSample<f32>,
    {
        output.fill(T::from_sample(0.0));
        let volume = f32::from_bits(self.volume.load(Ordering::Acquire));
        let generation = self.generation.load(Ordering::Acquire);
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.generation != generation)
        {
            let current = self.current.take().expect("current PCM chunk exists");
            recycle_chunk(&self.recycled, current.chunk);
        }
        let mut written = 0;
        while written < output.len() {
            if self.generation.load(Ordering::Acquire) != generation {
                break;
            }
            if self.current.is_none() {
                match self.receiver.try_recv() {
                    Ok(chunk) => {
                        if chunk.generation == generation {
                            self.current = Some(chunk);
                            self.current_offset = 0;
                        } else {
                            recycle_chunk(&self.recycled, chunk.chunk);
                        }
                        continue;
                    }
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                }
            }
            let current = self.current.as_mut().expect("PCM chunk was just loaded");
            let available = current.chunk.samples.len() - self.current_offset;
            let count = available.min(output.len() - written);
            for (destination, source) in output[written..written + count]
                .iter_mut()
                .zip(&current.chunk.samples[self.current_offset..self.current_offset + count])
            {
                *destination = T::from_sample(*source * volume);
            }
            written += count;
            self.current_offset += count;
            if self.current_offset == current.chunk.samples.len() {
                let completed = self.current.take().expect("current PCM chunk exists");
                recycle_chunk(&self.recycled, completed.chunk);
            }
        }
        if self.generation.load(Ordering::Acquire) != generation {
            output.fill(T::from_sample(0.0));
            written = 0;
            if let Some(current) = self.current.take() {
                recycle_chunk(&self.recycled, current.chunk);
            }
        }
        let channels = usize::from(self.channels);
        self.stats
            .rendered_frames
            .fetch_add((written / channels) as u64, Ordering::Relaxed);
        let missing = output.len() - written;
        if missing > 0 {
            self.stats
                .underrun_frames
                .fetch_add((missing / channels) as u64, Ordering::Relaxed);
            self.stats.underrun_events.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn recycle_chunk(recycled: &SyncSender<PcmChunk>, mut chunk: PcmChunk) {
    chunk.samples.clear();
    chunk.frames = 0;
    let _ = recycled.try_send(chunk);
}

fn select_config(device: &Device, info: &AudioInfo) -> Result<SupportedStreamConfig, AppError> {
    let mut candidates = device
        .supported_output_configs()
        .map_err(|_| output_error("playback_output_config_unavailable"))?
        .filter(|config| {
            config.channels() == info.channels
                && config.min_sample_rate() <= info.sample_rate_hz
                && config.max_sample_rate() >= info.sample_rate_hz
                && sample_format_priority(config.sample_format()).is_some()
        })
        .collect::<Vec<_>>();
    candidates
        .sort_by_key(|config| sample_format_priority(config.sample_format()).unwrap_or(u8::MAX));
    candidates
        .into_iter()
        .next()
        .map(|config| config.with_sample_rate(info.sample_rate_hz))
        .ok_or_else(|| output_error("playback_output_config_unsupported"))
}

fn sample_format_priority(format: SampleFormat) -> Option<u8> {
    match format {
        SampleFormat::F32 => Some(0),
        SampleFormat::I16 => Some(1),
        SampleFormat::U16 => Some(2),
        SampleFormat::I24 => Some(3),
        SampleFormat::U24 => Some(4),
        SampleFormat::I32 => Some(5),
        SampleFormat::U32 => Some(6),
        SampleFormat::F64 => Some(7),
        SampleFormat::I8 => Some(8),
        SampleFormat::U8 => Some(9),
        SampleFormat::I64 => Some(10),
        SampleFormat::U64 => Some(11),
        _ => None,
    }
}

fn build_stream(
    device: &Device,
    config: StreamConfig,
    reader: PcmCallbackReader,
    sample_format: SampleFormat,
    failed: Arc<AtomicBool>,
) -> Result<Stream, AppError> {
    match sample_format {
        SampleFormat::F32 => build_typed_stream::<f32>(device, config, reader, failed),
        SampleFormat::I16 => build_typed_stream::<i16>(device, config, reader, failed),
        SampleFormat::U16 => build_typed_stream::<u16>(device, config, reader, failed),
        SampleFormat::I24 => build_typed_stream::<cpal::I24>(device, config, reader, failed),
        SampleFormat::U24 => build_typed_stream::<cpal::U24>(device, config, reader, failed),
        SampleFormat::I32 => build_typed_stream::<i32>(device, config, reader, failed),
        SampleFormat::U32 => build_typed_stream::<u32>(device, config, reader, failed),
        SampleFormat::F64 => build_typed_stream::<f64>(device, config, reader, failed),
        SampleFormat::I8 => build_typed_stream::<i8>(device, config, reader, failed),
        SampleFormat::U8 => build_typed_stream::<u8>(device, config, reader, failed),
        SampleFormat::I64 => build_typed_stream::<i64>(device, config, reader, failed),
        SampleFormat::U64 => build_typed_stream::<u64>(device, config, reader, failed),
        _ => return Err(output_error("playback_output_sample_format_unsupported")),
    }
    .map_err(|_| output_error("playback_output_stream_create_failed"))
}

fn build_typed_stream<T>(
    device: &Device,
    config: StreamConfig,
    mut reader: PcmCallbackReader,
    failed: Arc<AtomicBool>,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    device.build_output_stream(
        config,
        move |output: &mut [T], _| reader.fill(output),
        move |_| {
            failed.store(true, Ordering::Release);
        },
        None,
    )
}

fn output_error(code: &str) -> AppError {
    let mut error = AppError::new(AppErrorKind::Playback, code, "audio output failed");
    error.retryable = false;
    error
}

fn output_cancelled() -> AppError {
    AppError::new(
        AppErrorKind::Cancelled,
        "playback_output_send_cancelled",
        "audio output send was cancelled",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(
        channels: u16,
    ) -> (
        PcmOutputSender,
        PcmCallbackReader,
        Arc<SharedOutputStats>,
        Arc<Mutex<Receiver<PcmChunk>>>,
    ) {
        let (sender, receiver) = sync_channel(2);
        let (recycled_sender, recycled_receiver) = sync_channel(3);
        let recycled_receiver = Arc::new(Mutex::new(recycled_receiver));
        let stats = Arc::new(SharedOutputStats::default());
        let generation = Arc::new(AtomicU64::new(1));
        let volume = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
        (
            PcmOutputSender {
                channels,
                sender,
                recycled: Arc::clone(&recycled_receiver),
                generation: Arc::clone(&generation),
            },
            PcmCallbackReader {
                receiver,
                recycled: recycled_sender,
                current: None,
                current_offset: 0,
                channels,
                stats: Arc::clone(&stats),
                generation,
                volume,
            },
            stats,
            recycled_receiver,
        )
    }

    fn chunk(samples: &[f32], channels: u16) -> PcmChunk {
        PcmChunk {
            samples: samples.to_vec(),
            frames: samples.len() / usize::from(channels),
        }
    }

    #[test]
    fn callback_crosses_chunk_boundaries_and_fills_remaining_silence() {
        let (sender, mut reader, stats, _) = queue(2);
        sender
            .send(chunk(&[0.1, 0.2, 0.3, 0.4], 2))
            .expect("queue first chunk");
        sender
            .send(chunk(&[0.5, 0.6], 2))
            .expect("queue second chunk");
        let mut output = [1.0_f32; 8];
        reader.fill(&mut output);
        let expected = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.0, 0.0];
        for (actual, expected) in output.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 0.000_1);
        }
        assert_eq!(
            stats.snapshot(),
            OutputStats {
                rendered_frames: 3,
                underrun_frames: 1,
                underrun_events: 1,
            }
        );
    }

    #[test]
    fn exhausted_buffers_are_recycled_by_the_producer() {
        let (sender, mut reader, _, recycled) = queue(1);
        sender.send(chunk(&[0.25], 1)).expect("queue PCM");
        let mut output = [0.0_f32; 1];
        reader.fill(&mut output);
        let completed = recycled
            .lock()
            .expect("recycle lock")
            .try_recv()
            .expect("completed buffer must be recycled");
        assert!(completed.samples.is_empty());
        reader
            .recycled
            .try_send(completed)
            .expect("return recycled buffer");

        sender.send(chunk(&[0.75], 1)).expect("reuse PCM buffer");
        assert!(recycled.lock().expect("recycle lock").try_recv().is_err());
        reader.fill(&mut output);
        assert_eq!(output, [0.75]);
    }

    #[test]
    fn sender_rejects_empty_or_misaligned_chunks() {
        let (sender, _, _, _) = queue(2);
        for chunk in [
            PcmChunk {
                samples: Vec::new(),
                frames: 0,
            },
            PcmChunk {
                samples: vec![0.0; 3],
                frames: 2,
            },
        ] {
            let error = sender.send(chunk).expect_err("invalid chunk must fail");
            assert_eq!(error.code, "playback_output_chunk_invalid");
            assert_eq!(error.kind, AppErrorKind::Playback);
        }
    }

    #[test]
    fn cancellable_send_honors_an_already_cancelled_generation() {
        let (sender, _, _, _) = queue(1);
        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let error = sender
            .send_cancellable(chunk(&[0.25], 1), &cancellation)
            .expect_err("cancelled send must fail");
        assert_eq!(error.code, "playback_output_send_cancelled");
        assert_eq!(error.kind, AppErrorKind::Cancelled);
    }

    #[test]
    fn callback_converts_to_device_samples_without_blocking_queues() {
        let (sender, mut reader, _, _) = queue(1);
        sender.send(chunk(&[1.0, -1.0, 0.5], 1)).expect("queue PCM");
        let mut output = [0_i16; 4];
        reader.fill(&mut output);
        assert_eq!(output[0], i16::MAX);
        assert_eq!(output[1], i16::MIN);
        assert!((output[2] - 16_384).abs() <= 1);
        assert_eq!(output[3], 0);
    }

    #[test]
    fn generation_change_discards_queued_pcm() {
        let (sender, mut reader, _, _) = queue(1);
        sender.send(chunk(&[0.25], 1)).expect("queue old PCM");
        sender.generation.fetch_add(1, Ordering::AcqRel);
        sender.send(chunk(&[0.75], 1)).expect("queue new PCM");
        let mut output = [0.0_f32; 1];
        reader.fill(&mut output);
        assert_eq!(output, [0.75]);
    }

    #[test]
    fn callback_applies_realtime_volume_and_mute() {
        let (sender, mut reader, _, _) = queue(1);
        reader.volume.store(0.5_f32.to_bits(), Ordering::Release);
        sender.send(chunk(&[0.8, -0.4], 1)).expect("queue PCM");
        let mut output = [0.0_f32; 2];
        reader.fill(&mut output);
        assert!((output[0] - 0.4).abs() < 0.000_1);
        assert!((output[1] + 0.2).abs() < 0.000_1);

        reader.volume.store(0.0_f32.to_bits(), Ordering::Release);
        sender.send(chunk(&[0.8], 1)).expect("queue muted PCM");
        reader.fill(&mut output[..1]);
        assert_eq!(output[0], 0.0);
    }
}
