use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{
    domain::{model::QualityLevel, AppError, AppErrorKind, MusicSource, SourceTrackId},
    providers::{
        async_util::{run_cancellable, Race},
        media_fetch::{FetchedMedia, MediaFetchOptions, MediaFetchService},
        CancellationToken, MediaResolutionService,
    },
};

use super::cache::{AudioCache, CachedAudio};

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(30);

pub enum LoadedSource {
    Cached(CachedAudio),
    Fetched(FetchedMedia),
}

pub fn load_media(
    resolver: &MediaResolutionService,
    fetcher: &MediaFetchService,
    cache: &Arc<AudioCache>,
    track: &SourceTrackId,
    quality: QualityLevel,
    cancellation: &CancellationToken,
) -> Result<LoadedSource, AppError> {
    if let Ok(Some(cached)) = cache.get(track, quality) {
        return Ok(LoadedSource::Cached(cached));
    }
    let source = track.source;
    let resolved = tauri::async_runtime::block_on(run_cancellable(
        resolver.resolve(track.clone(), quality),
        Instant::now() + RESOLVE_TIMEOUT,
        cancellation,
    ));
    let resolved = match resolved {
        Race::Ready(result) => result?,
        Race::TimedOut => {
            return Err(AppError::new(
                AppErrorKind::Timeout,
                "playback_resolve_timeout",
                "media resolution timed out",
            )
            .with_provider(source));
        }
        Race::Cancelled => return Err(cancelled(source)),
    };
    let fetched = tauri::async_runtime::block_on(fetcher.fetch(
        &resolved,
        MediaFetchOptions {
            cancellation: cancellation.clone(),
            ..MediaFetchOptions::default()
        },
    ))?;
    Ok(match cache.put(fetched, quality) {
        Ok(cached) => LoadedSource::Cached(cached),
        Err(failure) => {
            let failure = *failure;
            LoadedSource::Fetched(failure.media)
        }
    })
}

fn cancelled(source: MusicSource) -> AppError {
    AppError::new(
        AppErrorKind::Cancelled,
        "playback_resolve_cancelled",
        "media resolution was cancelled",
    )
    .with_provider(source)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("project root")
                .join(".agent/tmp/media-loader-tests")
                .join(std::process::id().to_string());
            if root.exists() {
                fs::remove_dir_all(&root).expect("remove prior loader test");
            }
            fs::create_dir_all(root.join("tmp")).expect("create loader temporary directory");
            Self(root)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn cache_hits_bypass_resolution_and_misses_honor_cancellation() {
        let directory = TestDirectory::new();
        let track = SourceTrackId::new(MusicSource::Netease, "cached").expect("track ID");
        let path = directory.0.join("tmp/source.tmp");
        fs::write(&path, b"cached audio").expect("write synthetic media");
        let cache = Arc::new(AudioCache::open(&directory.0, 1024).expect("open cache"));
        drop(
            cache
                .put(
                    FetchedMedia::from_path_for_test(track.clone(), path),
                    QualityLevel::High,
                )
                .expect("store media"),
        );
        let resolver = MediaResolutionService::new(None, None, None).expect("resolver");
        let fetcher = MediaFetchService::new(&directory.0, None).expect("fetcher");
        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let loaded = load_media(
            &resolver,
            &fetcher,
            &cache,
            &track,
            QualityLevel::High,
            &cancellation,
        )
        .expect("cached media must not need resolution");
        let LoadedSource::Cached(cached) = loaded else {
            panic!("cache hit must return a cached lease");
        };
        assert_eq!(
            fs::read(cached.path()).expect("read cached media"),
            b"cached audio"
        );
        drop(cached);

        let missing = SourceTrackId::new(MusicSource::Netease, "missing").expect("track ID");
        let error = load_media(
            &resolver,
            &fetcher,
            &cache,
            &missing,
            QualityLevel::High,
            &cancellation,
        )
        .err()
        .expect("cancelled cache miss must fail");
        assert_eq!(error.kind, AppErrorKind::Cancelled);
    }
}
