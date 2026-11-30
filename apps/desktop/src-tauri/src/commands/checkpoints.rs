//! A turn's file changes (`checkpoints`): whether they're undone, undo and
//! redo, and both sides of one file for the diff view.

use serde::Serialize;

use crate::checkpoints::{self, ApplyReport, FileSides};

fn store() -> Result<&'static checkpoints::Checkpoints, String> {
    checkpoints::store().ok_or_else(|| "Undo isn't available.".to_string())
}

/// A turn's saved changes, as the "Changed N files" row needs them after a reload.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnChangesState {
    pub undone: bool,
    /// The folder the changes are in.
    pub folder: String,
}

/// `None` when the turn's changes are not saved (any more).
#[tauri::command]
pub async fn get_turn_changes(
    conversation_id: String,
    request_id: String,
) -> Result<Option<TurnChangesState>, String> {
    let store = store()?;
    Ok(store
        .load(&conversation_id, &request_id)
        .map(|r| TurnChangesState {
            undone: r.undone,
            folder: r.root.to_string_lossy().to_string(),
        }))
}

/// Undo (`undo` true) or redo the turn's changes.
#[tauri::command]
pub async fn undo_turn_changes(
    conversation_id: String,
    request_id: String,
    undo: bool,
) -> Result<ApplyReport, String> {
    let store = store()?;
    tokio::task::spawn_blocking(move || store.apply(&conversation_id, &request_id, undo))
        .await
        .map_err(|e| e.to_string())?
}

/// Both sides of one changed file.
#[tauri::command]
pub async fn get_turn_file_diff(
    conversation_id: String,
    request_id: String,
    path: String,
) -> Result<FileSides, String> {
    let store = store()?;
    tokio::task::spawn_blocking(move || store.sides(&conversation_id, &request_id, &path))
        .await
        .map_err(|e| e.to_string())?
}
