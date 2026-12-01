use std::{
    fs,
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{de::DeserializeOwned, Serialize};

use crate::{
    diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger},
    domain::{
        model::{
            LibraryExport, LibraryImportSummary, LibrarySnapshot, LocalCollectionFavorite,
            LocalCollectionItem, LocalCollectionKind, LocalPlaylist, PlayHistoryEntry, Track,
            UserProfile,
        },
        AppError, AppErrorKind, MusicSource, SourceId, SourceTrackId,
    },
    providers::{
        netease::NeteaseClient, qq::QqClient, Page, PageRequest, ProviderCapability,
        ProviderRegistry, UserPlaylists,
    },
    security::session::AccountSessionStore,
    storage::{
        Database, LibraryStore, LibraryTransferStore, LocalCollectionFavoriteStore,
        LocalPlaylistStore,
    },
};

const MAX_LIBRARY_TRANSFER_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPlaylistDetail {
    pub playlist: LocalPlaylist,
    pub tracks: Page<Track>,
}

pub struct LibraryService {
    registry: ProviderRegistry,
    store: LibraryStore,
    local_store: LocalPlaylistStore,
    collection_store: LocalCollectionFavoriteStore,
    transfer_store: LibraryTransferStore,
    session_store: Option<AccountSessionStore>,
    logger: Option<Arc<RuntimeLogger>>,
}

impl LibraryService {
    pub fn new(
        logger: Arc<RuntimeLogger>,
        database: Arc<Database>,
        session_store: Option<AccountSessionStore>,
    ) -> Result<Self, AppError> {
        let mut registry = ProviderRegistry::default();
        let netease = match session_store.clone() {
            Some(store) => NeteaseClient::with_session_store(store)?,
            None => NeteaseClient::new()?,
        };
        registry.register(netease)?;
        registry.register(QqClient::new()?)?;
        Ok(Self {
            registry,
            store: LibraryStore::new(Arc::clone(&database)),
            local_store: LocalPlaylistStore::new(Arc::clone(&database)),
            collection_store: LocalCollectionFavoriteStore::new(Arc::clone(&database)),
            transfer_store: LibraryTransferStore::new(Arc::clone(&database)),
            session_store,
            logger: Some(logger),
        })
    }

    pub async fn profile(
        &self,
        source: MusicSource,
    ) -> Result<LibrarySnapshot<UserProfile>, AppError> {
        self.ensure_supported(source)?;
        let account_id = self.account_id(source)?;
        let provider = self.registry.get(source)?;
        self.fetch(source, account_id, "profile", 0, 0, provider.user_profile())
            .await
    }

    pub async fn playlists(
        &self,
        source: MusicSource,
        page: PageRequest,
    ) -> Result<LibrarySnapshot<UserPlaylists>, AppError> {
        page.validate()?;
        self.ensure_supported(source)?;
        let account_id = self.account_id(source)?;
        let provider = self.registry.get(source)?;
        self.fetch(
            source,
            account_id,
            "playlists",
            page.page,
            page.limit,
            provider.user_playlists(page),
        )
        .await
    }

    pub async fn favorites(
        &self,
        source: MusicSource,
        page: PageRequest,
    ) -> Result<LibrarySnapshot<Page<Track>>, AppError> {
        page.validate()?;
        self.ensure_supported(source)?;
        let account_id = self.account_id(source)?;
        let provider = self.registry.get(source)?;
        self.fetch(
            source,
            account_id,
            "favorites",
            page.page,
            page.limit,
            provider.favorites(page),
        )
        .await
    }

    pub async fn history(
        &self,
        source: MusicSource,
        page: PageRequest,
    ) -> Result<LibrarySnapshot<Page<PlayHistoryEntry>>, AppError> {
        page.validate()?;
        self.ensure_supported(source)?;
        let account_id = self.account_id(source)?;
        let provider = self.registry.get(source)?;
        self.fetch(
            source,
            account_id,
            "history",
            page.page,
            page.limit,
            provider.play_history(page),
        )
        .await
    }

    pub async fn local_playlists(&self) -> Result<Vec<LocalPlaylist>, AppError> {
        self.run_local(|store| store.list()).await
    }

    pub async fn create_local_playlist(&self, name: String) -> Result<LocalPlaylist, AppError> {
        self.run_local(move |store| store.create(&name)).await
    }

    pub async fn rename_local_playlist(
        &self,
        playlist_id: String,
        name: String,
    ) -> Result<LocalPlaylist, AppError> {
        self.run_local(move |store| store.rename(&playlist_id, &name))
            .await
    }

    pub async fn delete_local_playlist(&self, playlist_id: String) -> Result<(), AppError> {
        self.run_local(move |store| store.delete(&playlist_id))
            .await
    }

    pub async fn local_playlist(
        &self,
        playlist_id: String,
        page: PageRequest,
    ) -> Result<LocalPlaylistDetail, AppError> {
        self.run_local(move |store| {
            let (playlist, tracks) = store.get(&playlist_id, page)?;
            Ok(LocalPlaylistDetail { playlist, tracks })
        })
        .await
    }

    pub async fn add_to_local_playlist(
        &self,
        playlist_id: String,
        tracks: Vec<Track>,
    ) -> Result<LocalPlaylist, AppError> {
        self.run_local(move |store| store.add_tracks(&playlist_id, &tracks))
            .await
    }

    pub async fn remove_from_local_playlist(
        &self,
        playlist_id: String,
        track_id: SourceTrackId,
    ) -> Result<(), AppError> {
        self.run_local(move |store| store.remove_track(&playlist_id, &track_id))
            .await
    }

    pub async fn reorder_local_playlist(
        &self,
        playlist_id: String,
        track_id: SourceTrackId,
        new_index: usize,
    ) -> Result<(), AppError> {
        self.run_local(move |store| store.reorder_track(&playlist_id, &track_id, new_index))
            .await
    }

    pub async fn save_queue_to_local_playlist(
        &self,
        playlist_id: Option<String>,
        name: Option<String>,
        tracks: Vec<Track>,
    ) -> Result<LocalPlaylist, AppError> {
        if tracks.is_empty() {
            return Err(AppError::new(
                AppErrorKind::InvalidInput,
                "local_playlist_queue_empty",
                "the playback queue is empty",
            ));
        }
        self.run_local(move |store| match (playlist_id, name) {
            (Some(playlist_id), None) => store.add_tracks(&playlist_id, &tracks),
            (None, Some(name)) => {
                let playlist = store.create(&name)?;
                store.add_tracks(&playlist.id, &tracks)
            }
            _ => Err(AppError::invalid_input(
                "choose either an existing local playlist or a new playlist name",
            )),
        })
        .await
    }

    pub async fn local_collection_favorite(
        &self,
        kind: LocalCollectionKind,
        id: SourceId,
    ) -> Result<bool, AppError> {
        let store = self.collection_store.clone();
        tauri::async_runtime::spawn_blocking(move || store.contains(kind, &id))
            .await
            .map_err(|_| AppError::internal("local collection storage task failed"))?
    }

    pub async fn set_local_collection_favorite(
        &self,
        item: LocalCollectionItem,
        favorite: bool,
    ) -> Result<bool, AppError> {
        let store = self.collection_store.clone();
        tauri::async_runtime::spawn_blocking(move || store.set(&item, favorite))
            .await
            .map_err(|_| AppError::internal("local collection storage task failed"))?
    }

    pub async fn local_collection_favorites(
        &self,
    ) -> Result<Vec<LocalCollectionFavorite>, AppError> {
        let store = self.collection_store.clone();
        tauri::async_runtime::spawn_blocking(move || store.list())
            .await
            .map_err(|_| AppError::internal("local collection storage task failed"))?
    }

    pub async fn export_library(&self, directory: PathBuf) -> Result<PathBuf, AppError> {
        let store = self.transfer_store.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if !directory.is_absolute() {
                return Err(AppError::invalid_input(
                    "the library export directory must be an absolute path",
                ));
            }
            if !directory.is_dir() {
                return Err(AppError::invalid_input(
                    "the library export directory is unavailable",
                ));
            }
            let export = store.export()?;
            let payload = serde_json::to_vec_pretty(&export).map_err(|_| {
                AppError::new(
                    AppErrorKind::Storage,
                    "library_export_serialize_failed",
                    "the library export could not be serialized",
                )
            })?;
            if payload.len() > MAX_LIBRARY_TRANSFER_BYTES {
                return Err(AppError::new(
                    AppErrorKind::InvalidInput,
                    "library_export_too_large",
                    "the library export is too large",
                ));
            }
            let now = now_ms();
            let destination = unique_export_path(&directory, now)?;
            let temporary = directory.join(format!(".oaic-library-{now:020}.tmp"));
            fs::write(&temporary, &payload)?;
            fs::rename(&temporary, &destination)?;
            Ok(destination)
        })
        .await
        .map_err(|_| AppError::internal("library export task failed"))?
    }

    pub async fn import_library(&self, content: String) -> Result<LibraryImportSummary, AppError> {
        if content.len() > MAX_LIBRARY_TRANSFER_BYTES {
            return Err(AppError::new(
                AppErrorKind::InvalidInput,
                "library_import_too_large",
                "the library import file is too large",
            ));
        }
        let export: LibraryExport = serde_json::from_str(&content).map_err(|_| {
            AppError::new(
                AppErrorKind::InvalidInput,
                "library_import_json_invalid",
                "the library import file is not valid",
            )
        })?;
        let store = self.transfer_store.clone();
        tauri::async_runtime::spawn_blocking(move || store.import(&export))
            .await
            .map_err(|_| AppError::internal("library import task failed"))?
    }

    async fn run_local<T>(
        &self,
        operation: impl FnOnce(LocalPlaylistStore) -> Result<T, AppError> + Send + 'static,
    ) -> Result<T, AppError>
    where
        T: Send + 'static,
    {
        let store = self.local_store.clone();
        tauri::async_runtime::spawn_blocking(move || operation(store))
            .await
            .map_err(|_| AppError::internal("local playlist storage task failed"))?
    }

    fn ensure_supported(&self, source: MusicSource) -> Result<(), AppError> {
        let provider = self.registry.get(source)?;
        if provider
            .capabilities()
            .supports(ProviderCapability::UserLibrary)
        {
            return Ok(());
        }
        let mut error = AppError::new(
            AppErrorKind::Unavailable,
            "provider_capability_unsupported",
            "provider does not support UserLibrary",
        )
        .with_provider(source);
        error.retryable = false;
        Err(error)
    }

    #[cfg(windows)]
    fn account_id(&self, source: MusicSource) -> Result<String, AppError> {
        let store = self
            .session_store
            .as_ref()
            .ok_or_else(|| session_required(source))?;
        let session = store
            .load("netease")
            .map_err(|_| session_required(source))?
            .ok_or_else(|| session_required(source))?;
        session
            .field("account_id")
            .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .map(str::to_string)
            .ok_or_else(|| session_required(source))
    }

    #[cfg(not(windows))]
    fn account_id(&self, source: MusicSource) -> Result<String, AppError> {
        Err(session_required(source))
    }

    async fn fetch<T>(
        &self,
        source: MusicSource,
        account_id: String,
        kind: &'static str,
        page: u32,
        limit: u32,
        operation: impl Future<Output = Result<T, AppError>> + Send,
    ) -> Result<LibrarySnapshot<T>, AppError>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
    {
        match operation.await {
            Ok(data) => {
                let store = self.store.clone();
                let saved = tauri::async_runtime::spawn_blocking(move || {
                    let result = store.save(source, &account_id, kind, page, limit, &data);
                    (result, data)
                })
                .await;
                match saved {
                    Ok((Ok(synced_at_ms), data)) => Ok(LibrarySnapshot {
                        data,
                        synced_at_ms,
                        stale: false,
                        warning: None,
                    }),
                    Ok((Err(error), data)) => {
                        self.log(source, kind, Some(&error), false);
                        Ok(LibrarySnapshot {
                            data,
                            synced_at_ms: now_ms(),
                            stale: false,
                            warning: None,
                        })
                    }
                    Err(_) => Err(AppError::internal("user library storage task failed")),
                }
            }
            Err(error) if can_use_snapshot(&error) => {
                let store = self.store.clone();
                let cached = tauri::async_runtime::spawn_blocking(move || {
                    store.load(source, &account_id, kind, page, limit)
                })
                .await;
                if let Ok(Ok(Some(mut snapshot))) = cached {
                    self.log(source, kind, Some(&error), true);
                    snapshot.warning = Some(error);
                    return Ok(snapshot);
                }
                self.log(source, kind, Some(&error), false);
                Err(error)
            }
            Err(error) => {
                self.log(source, kind, Some(&error), false);
                Err(error)
            }
        }
    }

    fn log(&self, source: MusicSource, kind: &str, error: Option<&AppError>, stale: bool) {
        let Some(logger) = &self.logger else {
            return;
        };
        let level = if error.is_some() {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        let message = if stale {
            "user library request failed; returned a stale local mirror"
        } else {
            "user library request completed without a local fallback"
        };
        let mut record =
            LogRecord::new(level, "user.library", message).with_request(source.to_string(), kind);
        record.error_code = error.map(|error| error.code.clone());
        record.error_kind = error.map(|error| format!("{:?}", error.kind));
        let _ = logger.record(record);
    }
}

fn can_use_snapshot(error: &AppError) -> bool {
    matches!(
        error.kind,
        AppErrorKind::Timeout
            | AppErrorKind::RateLimited
            | AppErrorKind::Unavailable
            | AppErrorKind::Protocol
    )
}

fn session_required(source: MusicSource) -> AppError {
    let mut error = AppError::new(
        AppErrorKind::Unauthorized,
        "netease_session_required",
        "sign in to read this user library",
    )
    .with_provider(source);
    error.retryable = false;
    error
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn unique_export_path(directory: &Path, now: u64) -> Result<PathBuf, AppError> {
    let stem = format!("oaic-library-{now}");
    for index in 1..=1_000_u32 {
        let file_name = if index == 1 {
            format!("{stem}.json")
        } else {
            format!("{stem}-{index}.json")
        };
        let destination = directory.join(file_name);
        if destination.exists() {
            continue;
        }
        return Ok(destination);
    }
    Err(AppError::storage(
        "a unique library export file name could not be allocated",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(".agent/tmp/library-tests")
                .join(format!("{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("test directory");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn unsupported_library_is_not_hidden_by_cached_data() {
        let logger = Arc::new(
            RuntimeLogger::new(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .expect("project root")
                    .join(".agent/tmp"),
            )
            .expect("test logger"),
        );
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let service = LibraryService::new(logger, database, None).expect("library service");
        let error = tauri::async_runtime::block_on(
            service.playlists(MusicSource::Qq, PageRequest::default()),
        )
        .expect_err("QQ user library is not verified");
        assert_eq!(error.code, "provider_capability_unsupported");
        assert!(!error.retryable);
    }

    #[test]
    fn transient_failures_return_an_explicit_stale_mirror() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join(".agent/tmp")
            .join(format!("library-service-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let logger = Arc::new(RuntimeLogger::new(&root).expect("test logger"));
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let service =
            LibraryService::new(Arc::clone(&logger), database, None).expect("library service");
        let profile = UserProfile {
            id: crate::domain::SourceId::new(MusicSource::Netease, "123").expect("user ID"),
            nickname: "Cached listener".to_string(),
            avatar_url: None,
            signature: None,
            level: None,
            listen_songs: None,
            following_count: None,
            follower_count: None,
            playlist_count: None,
            vip_type: None,
            vip_level: None,
            vip_experience: None,
        };
        service
            .store
            .save(MusicSource::Netease, "123", "profile", 0, 0, &profile)
            .expect("seed mirror");
        let snapshot = tauri::async_runtime::block_on(service.fetch(
            MusicSource::Netease,
            "123".to_string(),
            "profile",
            0,
            0,
            async {
                Err::<UserProfile, _>(AppError::new(
                    AppErrorKind::Timeout,
                    "synthetic_timeout",
                    "synthetic timeout",
                ))
            },
        ))
        .expect("cached fallback");
        assert!(snapshot.stale);
        assert_eq!(snapshot.data.nickname, "Cached listener");
        assert_eq!(snapshot.warning.expect("warning").code, "synthetic_timeout");
        drop(service);
        drop(logger);
        std::fs::remove_dir_all(root).expect("remove test logs");
    }

    #[test]
    fn library_export_validates_directory_and_keeps_output_inside_it() {
        let root = TestDir::new("export-path");
        let logger = Arc::new(RuntimeLogger::new(&root.0).expect("test logger"));
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let service = LibraryService::new(logger, database, None).expect("library service");

        let relative_error = tauri::async_runtime::block_on(
            service.export_library(PathBuf::from("relative-export")),
        )
        .expect_err("relative directory rejected");
        assert_eq!(relative_error.kind, AppErrorKind::InvalidInput);

        let blocked = root.0.join("blocked");
        std::fs::write(&blocked, b"not a directory").expect("blocked path");
        let unavailable_error =
            tauri::async_runtime::block_on(service.export_library(blocked.clone()))
                .expect_err("unavailable directory rejected");
        assert_eq!(unavailable_error.kind, AppErrorKind::InvalidInput);

        let destination = tauri::async_runtime::block_on(service.export_library(root.0.clone()))
            .expect("export library");
        assert_eq!(destination.parent(), Some(root.0.as_path()));
        assert!(destination
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("oaic-library-")));
        let payload: LibraryExport =
            serde_json::from_slice(&std::fs::read(&destination).expect("export file"))
                .expect("export JSON");
        assert_eq!(payload.version, 1);
        assert!(std::fs::read_dir(&root.0)
            .expect("export directory")
            .filter_map(Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp")));
    }
}
