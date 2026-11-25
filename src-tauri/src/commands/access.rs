use std::sync::Arc;

use crate::{
    access::{TrackAccess, TrackAccessService},
    domain::model::Track,
};

use super::{require_main_window, CommandResult};

#[tauri::command]
pub fn get_track_access(
    window: tauri::WebviewWindow,
    service: tauri::State<'_, Arc<TrackAccessService>>,
    track: Track,
) -> CommandResult<TrackAccess> {
    require_main_window(&window)?;
    Ok(service.check(&track))
}
