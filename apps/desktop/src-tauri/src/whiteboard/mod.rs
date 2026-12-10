//! Whiteboards in chat. The model writes a board's structure (items, frames and
//! links, never positions) through typed tools (`agent_tools`); the board is
//! stored as an artifact of kind `whiteboard` and laid out by the renderer
//! (`src/artifacts/whiteboard/boardLayout.ts`). Everything here is pure: the
//! stored format (`spec`), applying the model's input with a list of problems
//! it can fix next call (`ops`), and the compact text form (`compact`).

pub mod compact;
pub mod ops;
pub mod spec;
pub mod user;

/// The artifact kind and the MIME type its JSON content is stored with.
pub const ARTIFACT_KIND: &str = "whiteboard";
pub const ARTIFACT_MIME: &str = "application/json";

/// Held while a board is read, changed and written back, by the model's tools
/// and by the canvas's saves alike, so neither overwrites the other unseen.
pub static WRITE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The board an artifact holds, or why it isn't one.
pub fn board_of(
    artifact: &crate::db::repository::artifacts::Artifact,
) -> Result<spec::Board, String> {
    if artifact.kind != ARTIFACT_KIND {
        return Err(format!(
            "artifact '{}' is '{}', not a whiteboard",
            artifact.id, artifact.kind
        ));
    }
    let json = artifact
        .content_json
        .as_ref()
        .ok_or_else(|| "This whiteboard has no content yet.".to_string())?;
    spec::Board::from_stored(json)
}
