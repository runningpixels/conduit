mod common;

use conduit_desktop::{
    agent_tools::{
        self, AgentToolContext, CREATE_SPREADSHEET_TOOL, CREATE_WHITEBOARD_TOOL,
        EDIT_WHITEBOARD_TOOL, READ_WHITEBOARD_TOOL,
    },
    db::repository::{artifacts, conversations},
    whiteboard,
};
use serde_json::{json, Value};

struct Env {
    pool: sqlx::SqlitePool,
    enc: conduit_desktop::encryption::Encryption,
    artifacts_dir: tempfile::TempDir,
    exports_dir: tempfile::TempDir,
    conversation_id: String,
}

async fn env() -> Env {
    let pool = common::setup_pool().await;
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    Env {
        pool,
        enc,
        artifacts_dir: tempfile::tempdir().unwrap(),
        exports_dir: tempfile::tempdir().unwrap(),
        conversation_id: conv.id,
    }
}

async fn call(env: &Env, tool: &str, args: Value) -> (Value, bool) {
    let ctx = AgentToolContext {
        headless: false,
        db: &env.pool,
        artifacts_dir: env.artifacts_dir.path(),
        exports_dir: env.exports_dir.path(),
        encryption: &env.enc,
        conversation_id: &env.conversation_id,
        source_message_id: None,
        workspace: None,
        search: Default::default(),
        image: None,
    };
    let result = agent_tools::execute_builtin_tool(&ctx, "call", "req", tool, &args)
        .await
        .expect("tool runs");
    (result.output, result.is_error)
}

fn retro() -> Value {
    json!({
        "title": "Sprint 14 retro",
        "items": [
            { "id": "went-well", "type": "frame", "text": "Went well" },
            { "id": "to-improve", "type": "frame", "text": "To improve" },
            { "id": "s1", "type": "sticky", "text": "Shipped search", "frame": "went-well" },
            { "id": "s2", "type": "sticky", "text": "Flaky CI", "frame": "to-improve" }
        ]
    })
}

#[tokio::test]
async fn create_stores_a_whiteboard_artifact() {
    let env = env().await;
    let (out, is_error) = call(&env, CREATE_WHITEBOARD_TOOL, retro()).await;
    assert!(!is_error, "{out}");
    assert_eq!(out["ok"], true);
    assert_eq!(out["created"], true);
    assert_eq!(out["kind"], "whiteboard");
    assert_eq!(
        (out["rev"].as_u64(), out["items"].as_u64()),
        (Some(1), Some(4))
    );
    assert_eq!(out["problems"], json!([]));
    let id = out["artifact_id"].as_str().unwrap();
    let artifact = artifacts::get(&env.pool, &env.enc, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(artifact.kind, "whiteboard");
    assert_eq!(artifact.title.as_deref(), Some("Sprint 14 retro"));
    assert_eq!(artifact.mime_type.as_deref(), Some("application/json"));
    let board = whiteboard::board_of(&artifact).unwrap();
    assert_eq!(
        board.item("s1").unwrap().parent.as_deref(),
        Some("went-well")
    );
    // Stored as `parent`; `frame` is only the model's word for it.
    let stored = artifact.content_json.unwrap();
    assert_eq!(stored["items"][2]["parent"], "went-well");
    assert!(stored["items"][2].get("frame").is_none());
}

#[tokio::test]
async fn problems_come_back_but_the_board_is_still_made() {
    let env = env().await;
    let (out, is_error) = call(
        &env,
        CREATE_WHITEBOARD_TOOL,
        json!({
            "title": "Flow",
            "items": [{ "id": "a", "type": "box", "text": "A" }],
            "links": [{ "from": "a", "to": "ghost" }]
        }),
    )
    .await;
    assert!(!is_error, "{out}");
    assert_eq!(out["links"], 0);
    assert!(out["problems"][0]
        .as_str()
        .unwrap()
        .contains("ghost doesn't exist"));
}

#[tokio::test]
async fn edit_then_read_shows_the_change() {
    let env = env().await;
    let (out, _) = call(&env, CREATE_WHITEBOARD_TOOL, retro()).await;
    let id = out["artifact_id"].as_str().unwrap().to_string();
    let (out, is_error) = call(
        &env,
        EDIT_WHITEBOARD_TOOL,
        json!({
            "artifact_id": id,
            "ops": [
                { "op": "add", "items": [
                    { "id": "actions", "type": "frame", "text": "Actions" },
                    { "id": "a1", "type": "sticky", "text": "Fix the Windows runner", "frame": "actions" }
                ], "links": [{ "from": "s2", "to": "a1", "label": "fixes" }] },
                { "op": "set", "title": "Retro &amp; actions" }
            ]
        }),
    )
    .await;
    assert!(!is_error, "{out}");
    assert_eq!(
        (
            out["rev"].as_u64(),
            out["items"].as_u64(),
            out["links"].as_u64()
        ),
        (Some(2), Some(6), Some(1))
    );
    assert_eq!(out["title"], "Retro & actions");
    let artifact = artifacts::get(&env.pool, &env.enc, &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(artifact.title.as_deref(), Some("Retro & actions"));

    let (out, is_error) = call(&env, READ_WHITEBOARD_TOOL, json!({ "artifact_id": id })).await;
    assert!(!is_error, "{out}");
    let text = out["board"].as_str().unwrap();
    assert!(
        text.starts_with(&format!(
            "Board \"Retro & actions\" (artifact_id {id}, rev 2, TB, 6 items, 1 links)"
        )),
        "{text}"
    );
    assert!(
        text.contains(
            "frame actions \"Actions\" contains:\n  sticky a1 \"Fix the Windows runner\""
        ),
        "{text}"
    );
    assert!(text.ends_with("s2 -> a1 \"fixes\""), "{text}");
}

#[tokio::test]
async fn edits_refuse_empty_ops_and_other_kinds() {
    let env = env().await;
    let (out, _) = call(&env, CREATE_WHITEBOARD_TOOL, retro()).await;
    let id = out["artifact_id"].as_str().unwrap().to_string();
    let (out, is_error) = call(
        &env,
        EDIT_WHITEBOARD_TOOL,
        json!({ "artifact_id": id, "ops": [] }),
    )
    .await;
    assert!(is_error, "{out}");
    // Nothing was saved: still rev 1.
    let artifact = artifacts::get(&env.pool, &env.enc, &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(whiteboard::board_of(&artifact).unwrap().rev, 1);

    let (sheet, _) = call(
        &env,
        CREATE_SPREADSHEET_TOOL,
        json!({ "title": "S", "sheets": [{ "name": "A", "rows": [[1]] }] }),
    )
    .await;
    let sheet_id = sheet["artifact_id"].as_str().unwrap();
    let (out, is_error) = call(
        &env,
        READ_WHITEBOARD_TOOL,
        json!({ "artifact_id": sheet_id }),
    )
    .await;
    assert!(is_error, "{out}");
}
