use std::sync::Arc;

use crate::{
    domain::{
        model::{SourceTrackLink, Track},
        SourceTrackId,
    },
    matching::{TrackMatchResults, TrackMatchService},
};

use super::{require_main_window, CommandResult};

#[tauri::command]
pub async fn find_track_matches(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<TrackMatchService>>,
    track: Track,
) -> CommandResult<TrackMatchResults> {
    require_main_window(&window)?;
    service.find(track).await
}

#[tauri::command]
pub async fn get_track_links(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<TrackMatchService>>,
    id: SourceTrackId,
) -> CommandResult<Vec<SourceTrackLink>> {
    require_main_window(&window)?;
    service.links(id).await
}

#[tauri::command]
pub async fn confirm_track_match(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<TrackMatchService>>,
    track: Track,
    candidate: Track,
) -> CommandResult<SourceTrackLink> {
    require_main_window(&window)?;
    service.confirm(track, candidate).await
}

#[tauri::command]
pub async fn remove_track_match(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<TrackMatchService>>,
    left: SourceTrackId,
    right: SourceTrackId,
) -> CommandResult<()> {
    require_main_window(&window)?;
    service.remove(left, right).await
}
