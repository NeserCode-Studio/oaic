use std::{
    fs,
    path::{Path, PathBuf},
    process,
    sync::Arc,
};

use app_template_lib::{
    diagnostics::logging::RuntimeLogger,
    domain::{
        model::{AlbumSummary, ArtistSummary, Availability, Track},
        AppErrorKind, MusicSource, SourceId, SourceTrackId,
    },
    library::LibraryService,
    providers::{
        netease::{logout, NeteaseQrController},
        PageRequest,
    },
    security::session::{AccountSession, AccountSessionStore, LocalSessionState},
    storage::{Database, LibraryStore, LocalPlaylistStore},
};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent/tmp/accounts-library-tests")
            .join(format!("{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create integration test directory");
        Self { path }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn track(source: MusicSource, native_id: &str) -> Track {
    Track {
        id: SourceTrackId::new(source, native_id).expect("track ID"),
        title: format!("Track {native_id}"),
        artists: vec![ArtistSummary {
            id: SourceId::new(source, "artist").expect("artist ID"),
            name: "Artist".to_string(),
        }],
        album: Some(AlbumSummary {
            id: SourceId::new(source, "album").expect("album ID"),
            name: "Album".to_string(),
            cover_url: None,
        }),
        duration_ms: 180_000,
        qualities: Vec::new(),
        availability: Availability::Available,
        introduction: None,
    }
}

#[cfg(windows)]
#[test]
fn logout_revokes_library_access_using_the_same_session_store() {
    let root = TestDir::new("logout");
    let store = AccountSessionStore::new(root.path.join("vault")).expect("session store");
    let database = Arc::new(Database::open(root.path.join("library.db")).expect("database"));
    let logger = Arc::new(RuntimeLogger::new(root.path.join("logs")).expect("logger"));
    let service = LibraryService::new(logger, database, Some(store.clone())).expect("library");

    let error = tauri::async_runtime::block_on(service.profile(MusicSource::Netease))
        .expect_err("logged-out profile read");
    assert_eq!(error.kind, AppErrorKind::Unauthorized);
    assert_eq!(error.code, "netease_session_required");

    let mut session = AccountSession::new("netease", 1_000, None).expect("session");
    session.insert("account_id", "123").expect("account ID");
    session
        .insert("music_u", "synthetic-session")
        .expect("synthetic credential");
    store.save(&session).expect("save session");
    assert_eq!(
        store.status("netease", 1_500).expect("status").state,
        LocalSessionState::Stored
    );

    let controller = Arc::new(NeteaseQrController::default());
    let status = logout(&controller, &store).expect("logout");
    assert_eq!(status.state, LocalSessionState::NotStored);
    let error = tauri::async_runtime::block_on(service.profile(MusicSource::Netease))
        .expect_err("profile read after logout");
    assert_eq!(error.code, "netease_session_required");
}

#[test]
fn account_mirrors_and_local_playlists_survive_database_reopen() {
    let root = TestDir::new("reopen");
    let database_path = root.path.join("library.db");
    let (playlist_id, netease, qq) = {
        let database = Arc::new(Database::open(&database_path).expect("create database"));
        let mirrors = LibraryStore::new(Arc::clone(&database));
        mirrors
            .save(
                MusicSource::Netease,
                "123",
                "profile",
                0,
                0,
                &serde_json::json!({ "nickname": "First" }),
            )
            .expect("first account mirror");
        mirrors
            .save(
                MusicSource::Netease,
                "456",
                "profile",
                0,
                0,
                &serde_json::json!({ "nickname": "Second" }),
            )
            .expect("second account mirror");

        let local = LocalPlaylistStore::new(database);
        let playlist = local.create("Mixed").expect("local playlist");
        let netease = track(MusicSource::Netease, "123");
        let qq = track(MusicSource::Qq, "song_mid");
        local
            .add_tracks(&playlist.id, &[netease.clone(), qq.clone()])
            .expect("add cross-source tracks");
        (playlist.id, netease, qq)
    };

    let database = Arc::new(Database::open(&database_path).expect("reopen database"));
    let mirrors = LibraryStore::new(Arc::clone(&database));
    let first = mirrors
        .load::<serde_json::Value>(MusicSource::Netease, "123", "profile", 0, 0)
        .expect("load first mirror")
        .expect("first mirror exists");
    let second = mirrors
        .load::<serde_json::Value>(MusicSource::Netease, "456", "profile", 0, 0)
        .expect("load second mirror")
        .expect("second mirror exists");
    assert_eq!(first.data["nickname"], "First");
    assert_eq!(second.data["nickname"], "Second");

    let local = LocalPlaylistStore::new(database);
    let (playlist, tracks) = local
        .get(&playlist_id, PageRequest::default())
        .expect("reopen local playlist");
    assert_eq!(playlist.name, "Mixed");
    assert_eq!(playlist.track_count, 2);
    assert_eq!(tracks.items, vec![netease, qq]);
}

#[cfg(windows)]
#[test]
#[ignore = "live Netease account API; run only with explicit authorization"]
fn live_netease_account_library() {
    let root = TestDir::new("live-library");
    let project_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("project root");
    let store = AccountSessionStore::new(project_root.join(".agent/session-vault"))
        .expect("account session store");
    let database = Arc::new(Database::in_memory().expect("in-memory database"));
    let logger = Arc::new(RuntimeLogger::new(root.path.join("logs")).expect("logger"));
    let service = LibraryService::new(logger, database, Some(store)).expect("library");
    let page = PageRequest::new(1, 1).expect("page");

    let profile = tauri::async_runtime::block_on(service.profile(MusicSource::Netease))
        .expect("live account profile");
    assert_eq!(profile.data.id.source, MusicSource::Netease);
    tauri::async_runtime::block_on(service.playlists(MusicSource::Netease, page))
        .expect("live account playlists");
    tauri::async_runtime::block_on(service.favorites(MusicSource::Netease, page))
        .expect("live account favorites");
    tauri::async_runtime::block_on(service.history(MusicSource::Netease, page))
        .expect("live account history");
}
