use std::sync::Arc;

use crate::{
    domain::{
        model::{
            LibrarySnapshot, LocalCollectionFavorite, LocalCollectionItem, LocalCollectionKind,
            LocalPlaylist, PlayHistoryEntry, Track, UserProfile,
        },
        MusicSource, SourceId, SourceTrackId,
    },
    library::{LibraryService, LocalPlaylistDetail},
    playback::PlaybackEngine,
    providers::{Page, PageRequest, UserPlaylists},
    storage::RecentlyPlayedStore,
};

use super::{require_main_window, CommandResult};

#[tauri::command]
pub fn export_library_json(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
) -> CommandResult<Option<String>> {
    require_main_window(&window)?;
    let Some(directory) = crate::downloads::platform::pick_directory()? else {
        return Ok(None);
    };
    let path = tauri::async_runtime::block_on(service.export_library(directory))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn import_library_json(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    content: String,
) -> CommandResult<crate::domain::model::LibraryImportSummary> {
    require_main_window(&window)?;
    service.import_library(content).await
}

#[tauri::command]
pub async fn get_user_profile(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    source: MusicSource,
) -> CommandResult<LibrarySnapshot<UserProfile>> {
    require_main_window(&window)?;
    service.profile(source).await
}

#[tauri::command]
pub async fn get_user_playlists(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    source: MusicSource,
    page: PageRequest,
) -> CommandResult<LibrarySnapshot<UserPlaylists>> {
    require_main_window(&window)?;
    service.playlists(source, page).await
}

#[tauri::command]
pub async fn get_favorite_tracks(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    source: MusicSource,
    page: PageRequest,
) -> CommandResult<LibrarySnapshot<Page<Track>>> {
    require_main_window(&window)?;
    service.favorites(source, page).await
}

#[tauri::command]
pub async fn get_play_history(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    source: MusicSource,
    page: PageRequest,
) -> CommandResult<LibrarySnapshot<Page<PlayHistoryEntry>>> {
    require_main_window(&window)?;
    service.history(source, page).await
}

#[tauri::command]
pub fn list_recent_plays(
    window: tauri::WebviewWindow,
    store: tauri::State<'_, Arc<RecentlyPlayedStore>>,
    limit: u32,
) -> CommandResult<Vec<PlayHistoryEntry>> {
    require_main_window(&window)?;
    store.list(limit)
}

#[tauri::command]
pub async fn list_local_playlists(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
) -> CommandResult<Vec<LocalPlaylist>> {
    require_main_window(&window)?;
    service.local_playlists().await
}

#[tauri::command]
pub async fn create_local_playlist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    name: String,
) -> CommandResult<LocalPlaylist> {
    require_main_window(&window)?;
    service.create_local_playlist(name).await
}

#[tauri::command]
pub async fn rename_local_playlist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    playlist_id: String,
    name: String,
) -> CommandResult<LocalPlaylist> {
    require_main_window(&window)?;
    service.rename_local_playlist(playlist_id, name).await
}

#[tauri::command]
pub async fn delete_local_playlist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    playlist_id: String,
) -> CommandResult<()> {
    require_main_window(&window)?;
    service.delete_local_playlist(playlist_id).await
}

#[tauri::command]
pub async fn get_local_playlist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    playlist_id: String,
    page: PageRequest,
) -> CommandResult<LocalPlaylistDetail> {
    require_main_window(&window)?;
    service.local_playlist(playlist_id, page).await
}

#[tauri::command]
pub async fn add_tracks_to_local_playlist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    playlist_id: String,
    tracks: Vec<Track>,
) -> CommandResult<LocalPlaylist> {
    require_main_window(&window)?;
    service.add_to_local_playlist(playlist_id, tracks).await
}

#[tauri::command]
pub async fn remove_local_playlist_track(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    playlist_id: String,
    track_id: SourceTrackId,
) -> CommandResult<()> {
    require_main_window(&window)?;
    service
        .remove_from_local_playlist(playlist_id, track_id)
        .await
}

#[tauri::command]
pub async fn reorder_local_playlist_track(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    playlist_id: String,
    track_id: SourceTrackId,
    new_index: usize,
) -> CommandResult<()> {
    require_main_window(&window)?;
    service
        .reorder_local_playlist(playlist_id, track_id, new_index)
        .await
}

#[tauri::command]
pub async fn save_queue_to_local_playlist(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    engine: tauri::State<'_, Arc<PlaybackEngine>>,
    playlist_id: Option<String>,
    name: Option<String>,
) -> CommandResult<LocalPlaylist> {
    require_main_window(&window)?;
    let tracks = engine
        .queue_snapshot()
        .items
        .into_iter()
        .map(|item| item.track)
        .collect();
    service
        .save_queue_to_local_playlist(playlist_id, name, tracks)
        .await
}

#[tauri::command]
pub async fn get_local_collection_favorite(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    kind: LocalCollectionKind,
    id: SourceId,
) -> CommandResult<bool> {
    require_main_window(&window)?;
    service.local_collection_favorite(kind, id).await
}

#[tauri::command]
pub async fn set_local_collection_favorite(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
    item: LocalCollectionItem,
    favorite: bool,
) -> CommandResult<bool> {
    require_main_window(&window)?;
    service.set_local_collection_favorite(item, favorite).await
}

#[tauri::command]
pub async fn list_local_collection_favorites(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<LibraryService>>,
) -> CommandResult<Vec<LocalCollectionFavorite>> {
    require_main_window(&window)?;
    service.local_collection_favorites().await
}
