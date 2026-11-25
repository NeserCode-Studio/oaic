use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};

use crate::{
    domain::{model::QualityLevel, SourceTrackId},
    providers::{media_fetch::MediaFetchService, CancellationToken, MediaResolutionService},
};

use super::{load_media, AudioCache, CachedAudio, LoadedSource};

pub trait NextTrackPrefetch: Send + Sync + 'static {
    fn schedule(&self, track: SourceTrackId, quality: QualityLevel);
    fn cancel(&self);
}

pub struct MediaPrefetcher {
    resolver: Arc<MediaResolutionService>,
    fetcher: Arc<MediaFetchService>,
    cache: Arc<AudioCache>,
    generation: Arc<AtomicU64>,
    task: Mutex<Option<PrefetchTask>>,
    ready: Arc<Mutex<Option<CachedAudio>>>,
}

struct PrefetchTask {
    cancellation: CancellationToken,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl MediaPrefetcher {
    pub fn new(
        resolver: Arc<MediaResolutionService>,
        fetcher: Arc<MediaFetchService>,
        cache: Arc<AudioCache>,
    ) -> Self {
        Self {
            resolver,
            fetcher,
            cache,
            generation: Arc::new(AtomicU64::new(1)),
            task: Mutex::new(None),
            ready: Arc::new(Mutex::new(None)),
        }
    }
}

impl NextTrackPrefetch for MediaPrefetcher {
    fn schedule(&self, track: SourceTrackId, quality: QualityLevel) {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let mut active = self.task.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(previous) = active.take() {
            stop_task(previous);
        }
        let cancellation = CancellationToken::default();
        let worker_cancellation = cancellation.clone();
        let resolver = Arc::clone(&self.resolver);
        let fetcher = Arc::clone(&self.fetcher);
        let cache = Arc::clone(&self.cache);
        let ready = Arc::clone(&self.ready);
        let current_generation = Arc::clone(&self.generation);
        let worker = std::thread::spawn(move || {
            let loaded = load_media(
                &resolver,
                &fetcher,
                &cache,
                &track,
                quality,
                &worker_cancellation,
            );
            let cached = match loaded {
                Ok(LoadedSource::Cached(cached)) => cached,
                Ok(LoadedSource::Fetched(_)) | Err(_) => return,
            };
            let mut ready = ready.lock().unwrap_or_else(|error| error.into_inner());
            if worker_cancellation.is_cancelled()
                || current_generation.load(Ordering::Acquire) != generation
            {
                return;
            }
            *ready = Some(cached);
        });
        *active = Some(PrefetchTask {
            cancellation,
            worker: Some(worker),
        });
    }

    fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let active = self
            .task
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(active) = active {
            stop_task(active);
        }
    }
}

impl Drop for MediaPrefetcher {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Some(active) = self
            .task
            .get_mut()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            stop_task(active);
        }
    }
}

fn stop_task(mut task: PrefetchTask) {
    task.cancellation.cancel();
    if let Some(worker) = task.worker.take() {
        let _ = worker.join();
    }
}
