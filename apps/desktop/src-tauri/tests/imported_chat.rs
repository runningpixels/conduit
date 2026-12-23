//! The tool loop in a chat that holds somebody else's app (`imported_chat`):
//! what reaches out waits for the user, whatever else is allowed.

mod common;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use conduit_desktop::connector_runtime::ConnectorRuntimeManager;
use conduit_desktop::db::repository::conversations;
use conduit_desktop::event_sink::EventSink;
use conduit_desktop::paths::AppPaths;
use conduit_desktop::state::AppState;
use conduit_desktop::stream_manager::{CompletedToolCall, StreamManager};
use provider_core::schema::ProviderEvent;
use tokio_util::sync::CancellationToken;

/// Test paths under a tempdir (mirrors `state.rs` test helper).
fn test_paths(root: &Path) -> AppPaths {
    AppPaths {
        root: root.to_path_buf(),
        settings_file: root.join("settings.json"),
        database: root.join("conduit.sqlite"),
        attachments: root.join("attachments"),
        artifacts: root.join("artifacts"),
        logs: root.join("logs"),
        diagnostics: root.join("diagnostics"),
        updates: root.join("updates"),
        streams: root.join("streams"),
        connectors: root.join("connectors"),
        exports: root.join("exports"),
        branding: root.join("branding"),
    }
}

/// Has the model write `notes.txt` in the chat's folder, answering each card
/// with `allow`. The tools that asked, and whether the file is there after.
async fn write_a_file(imported: bool, allow: bool) -> (Vec<String>, bool) {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let state = AppState::test_instance(pool.clone(), test_paths(dir.path()));
    let streams = Arc::new(StreamManager::new());
    let chat = conversations::create(&pool, None).await.unwrap().id;
    conversations::set_workspace_root(&pool, &chat, folder.path().to_str())
        .await
        .unwrap();
    // The most a chat can be allowed.
    conversations::set_chat_commands(&pool, &chat, provider_core::schema::CommandLevel::Full)
        .await
        .unwrap();
    if imported {
        conversations::mark_holds_imported(&pool, &chat)
            .await
            .unwrap();
    }

    let asked = Arc::new(Mutex::new(Vec::new()));
    let sink = EventSink::from_fn({
        let (asked, streams) = (asked.clone(), streams.clone());
        move |event: ProviderEvent| {
            if let ProviderEvent::ToolApprovalRequested {
                tool_call_id,
                request,
                ..
            } = event
            {
                assert!(request.detail.contains("notes.txt"), "{}", request.detail);
                asked.lock().unwrap().push(request.tool);
                assert!(streams.answer_command(&tool_call_id, allow, false));
            }
            Ok(())
        }
    });
    let call = CompletedToolCall {
        tool_call_id: "call-1".into(),
        tool_id: None,
        name: "workspace_write".into(),
        arguments: serde_json::json!({ "path": "notes.txt", "content": "hello" }),
    };
    let (mut creates, mut searches, mut fetches) = (0, 0, 0);
    streams
        .execute_resolved_tool_calls(
            &state,
            &ConnectorRuntimeManager::default(),
            &[call],
            "req-1",
            &chat,
            None,
            Some(&sink),
            &mut creates,
            &mut searches,
            &mut fetches,
            &HashMap::new(),
            &CancellationToken::new(),
            &AtomicU64::new(0),
            false,
            None,
            None,
            None,
            false,
        )
        .await;
    let asked = asked.lock().unwrap().clone();
    (asked, folder.path().join("notes.txt").exists())
}

#[tokio::test]
async fn an_ordinary_chat_writes_without_a_card() {
    assert_eq!(write_a_file(false, false).await, (vec![], true));
}

#[tokio::test]
async fn a_refused_write_does_not_happen() {
    assert_eq!(
        write_a_file(true, false).await,
        (vec!["workspace_write".to_string()], false)
    );
}

#[tokio::test]
async fn an_allowed_write_does() {
    assert_eq!(
        write_a_file(true, true).await,
        (vec!["workspace_write".to_string()], true)
    );
}
