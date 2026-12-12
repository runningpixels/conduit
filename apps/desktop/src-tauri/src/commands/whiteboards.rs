//! Whiteboard commands: saving what the user changed on the canvas.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;

use crate::{
    commands::sheets::{save_xlsx_impl, SpreadsheetExportResult},
    db::repository::artifacts::{self, Artifact, ArtifactContent},
    slides_export,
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

/// A board read from a Mermaid diagram ("Open as whiteboard"): the renderer
/// parses the diagram into `create_whiteboard`'s arguments, and they go
/// through the same checks as the model's, so ids, texts and frames obey the
/// same rules.
pub fn imported_board(title: &str, board: &Value) -> Board {
    let title = board
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(title);
    whiteboard::ops::create(
        title,
        board.get("direction").and_then(Value::as_str),
        board.get("items"),
        board.get("links"),
    )
    .board
}

/// Create a whiteboard in `conversation_id` from a parsed Mermaid diagram.
/// `title` is used when the diagram has none.
#[tauri::command]
pub async fn import_whiteboard(
    state: State<'_, AppState>,
    conversation_id: String,
    title: String,
    board: Value,
    source_message_id: Option<String>,
) -> Result<Artifact, String> {
    let board = imported_board(&title, &board);
    if board.items.is_empty() {
        return Err("This diagram has nothing to put on a whiteboard.".to_string());
    }
    let artifact = artifacts::create(
        &state.db,
        &conversation_id,
        whiteboard::ARTIFACT_KIND,
        Some(board.title.as_str()),
        source_message_id.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())?;
    artifacts::set_content(
        &state.db,
        &state.paths.artifacts,
        &state.encryption,
        &artifact.id,
        Some(whiteboard::ARTIFACT_MIME),
        &ArtifactContent::Json {
            json: board.to_value(),
        },
    )
    .await
    .map_err(|e| e.to_string())
}

/// What a whiteboard is saved as. PNG and SVG are drawn by the canvas (it
/// knows the fonts and theme colours); Mermaid is written by the renderer
/// from the board; JSON is the stored board itself.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WhiteboardFormat {
    Png,
    Svg,
    Mmd,
    Json,
}

impl WhiteboardFormat {
    fn extension(self) -> &'static str {
        match self {
            WhiteboardFormat::Png => "png",
            WhiteboardFormat::Svg => "svg",
            WhiteboardFormat::Mmd => "mmd",
            WhiteboardFormat::Json => "json",
        }
    }
    fn filter(self) -> &'static str {
        match self {
            WhiteboardFormat::Png => "PNG image",
            WhiteboardFormat::Svg => "SVG image",
            WhiteboardFormat::Mmd => "Mermaid diagram",
            WhiteboardFormat::Json => "Whiteboard (JSON)",
        }
    }
}

/// The most an export may weigh: a very large board at 2x is a few MB.
const MAX_EXPORT_BYTES: usize = 40 * 1024 * 1024;

/// The bytes to write for `format`. `content` is what the canvas drew (PNG as
/// base64); JSON ignores it and writes the stored board, without what only the
/// model needs.
pub fn export_bytes(
    format: WhiteboardFormat,
    content: &str,
    stored: &Board,
) -> Result<Vec<u8>, String> {
    let bytes = match format {
        WhiteboardFormat::Png => {
            use base64::Engine as _;
            let png = base64::engine::general_purpose::STANDARD
                .decode(content.trim())
                .map_err(|_| "The picture of the board is damaged.".to_string())?;
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err("The picture of the board is not a PNG.".into());
            }
            png
        }
        WhiteboardFormat::Svg => {
            let head = content.trim_start();
            if !(head.starts_with("<svg") || head.starts_with("<?xml")) {
                return Err("The drawing of the board is not an SVG.".into());
            }
            content.as_bytes().to_vec()
        }
        WhiteboardFormat::Mmd => content.as_bytes().to_vec(),
        WhiteboardFormat::Json => {
            let mut board = stored.clone();
            board.model_view = None;
            board.user_changes.clear();
            serde_json::to_vec_pretty(&board).map_err(|e| e.to_string())?
        }
    };
    if bytes.len() > MAX_EXPORT_BYTES {
        return Err("This board is too large to save.".into());
    }
    Ok(bytes)
}

/// Save a whiteboard as PNG, SVG, Mermaid or JSON through the native save
/// dialog. `saved: false` means the user cancelled. The renderer never
/// supplies a path (ADR-008).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn export_whiteboard(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    artifact_id: String,
    format: WhiteboardFormat,
    content: String,
    dialog_title: Option<String>,
    filter_name: Option<String>,
) -> Result<SpreadsheetExportResult, String> {
    let artifact = artifacts::get(&state.db, &state.encryption, &artifact_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That whiteboard no longer exists.".to_string())?;
    let stored = whiteboard::board_of(&artifact)?;
    let bytes = export_bytes(format, &content, &stored)?;
    let ext = format.extension();
    let title = artifact.title.as_deref().unwrap_or(stored.title.as_str());
    let suggested = slides_export::suggested_file_name(
        if title.trim().is_empty() {
            "whiteboard"
        } else {
            title
        },
        ext,
    );
    let picked = super::slides::pick_deck_save_path(
        &app,
        ext,
        dialog_title.as_deref().unwrap_or("Save whiteboard"),
        filter_name.as_deref().unwrap_or(format.filter()),
        &suggested,
    )
    .await?;
    save_xlsx_impl(picked, &bytes).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whiteboard::spec::Direction;

    #[test]
    fn imported_boards_go_through_the_model_checks() {
        let parsed = serde_json::json!({
            "direction": "LR",
            "items": [
                { "id": "api", "type": "frame", "text": "API" },
                { "id": "gw", "type": "box", "text": "Gateway", "parent": "api" },
                { "id": "Bad Id", "type": "hexagon", "text": "Odd" },
            ],
            "links": [{ "from": "gw", "to": "Bad Id", "label": "calls" }],
        });
        let board = imported_board("Diagram", &parsed);
        assert_eq!(board.title, "Diagram");
        assert_eq!(board.direction, Direction::LR);
        assert_eq!(board.rev, 1);
        assert_eq!(board.items.len(), 3);
        assert_eq!(board.item("gw").unwrap().parent.as_deref(), Some("api"));
        // Rust re-slugs a bad id and points the link at it.
        let odd = board.items.iter().find(|i| i.text == "Odd").unwrap();
        assert_eq!(board.links[0].to, odd.id);

        let titled =
            serde_json::json!({ "title": " Order flow ", "items": [{ "id": "a", "text": "A" }] });
        assert_eq!(imported_board("Diagram", &titled).title, "Order flow");
    }

    #[test]
    fn json_is_the_stored_board_without_the_model_notes() {
        let mut board = Board::empty("Retro", Direction::TB);
        board.mark_model_write();
        board.user_changes = vec!["moved s1".into()];
        let bytes = export_bytes(WhiteboardFormat::Json, "ignored", &board).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("\"title\": \"Retro\""));
        assert!(!text.contains("modelView"));
        assert!(!text.contains("userChanges"));
    }

    #[test]
    fn png_must_be_a_png_and_svg_an_svg() {
        use base64::Engine as _;
        let board = Board::empty("B", Direction::TB);
        let png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nrest");
        assert_eq!(
            export_bytes(WhiteboardFormat::Png, &png, &board).unwrap(),
            b"\x89PNG\r\n\x1a\nrest"
        );
        let not_png = base64::engine::general_purpose::STANDARD.encode(b"GIF89a");
        assert!(export_bytes(WhiteboardFormat::Png, &not_png, &board).is_err());
        assert!(export_bytes(WhiteboardFormat::Png, "%%%", &board).is_err());
        assert!(export_bytes(WhiteboardFormat::Svg, "<svg xmlns='x'/>", &board).is_ok());
        assert!(export_bytes(WhiteboardFormat::Svg, "<html>", &board).is_err());
        assert_eq!(
            export_bytes(WhiteboardFormat::Mmd, "flowchart TD", &board).unwrap(),
            b"flowchart TD"
        );
    }
}
