//! Whiteboard commands: saving what the user changed on the canvas.

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::{
    db::repository::artifacts::{self, Artifact, ArtifactContent},
    state::AppState,
    whiteboard::{self, spec::Board, user},
};

/// What a save did. `conflict` means the board was saved by someone else
/// (the model, or another window) since the renderer read it: nothing was
/// written, and `artifact` is the board as it now is.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum SaveWhiteboardResult {
    Saved { artifact: Artifact },
    Conflict { artifact: Artifact },
}

/// Save the canvas's board over the stored one, if the stored one is still
/// at `base_rev`.
#[tauri::command]
pub async fn save_whiteboard(
    state: State<'_, AppState>,
    artifact_id: String,
    board: Value,
    base_rev: u64,
) -> Result<SaveWhiteboardResult, String> {
    let incoming: Board = serde_json::from_value(board)
        .map_err(|e| format!("This whiteboard can't be saved: {e}"))?;
    let _write = whiteboard::WRITE_LOCK.lock().await;
    let artifact = artifacts::get(&state.db, &state.encryption, &artifact_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That whiteboard no longer exists.".to_string())?;
    let stored = whiteboard::board_of(&artifact)?;
    let saved = match user::save(&stored, incoming, base_rev) {
        Ok(board) => board,
        Err(user::SaveError::Conflict { .. }) => {
            return Ok(SaveWhiteboardResult::Conflict { artifact })
        }
        Err(e) => return Err(e.to_string()),
    };
    let artifact = artifacts::set_content(
        &state.db,
        &state.paths.artifacts,
        &state.encryption,
        &artifact_id,
        Some(whiteboard::ARTIFACT_MIME),
        &ArtifactContent::Json {
            json: saved.to_value(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(SaveWhiteboardResult::Saved { artifact })
}
