//! Tests for the agent loop core types and data structures.
//!
//! Covers:
//! - `RoundOutcome` default and construction
//! - `build_continuation_request` edge cases (empty calls, no tool results)
//! - Tool result truncation for large outputs
//! - Validation functions for agent guardrails and web search domains
//! - `CompletedToolCall` construction
//!
//! These tests do NOT require a running Tauri app or a live provider. They test
//! pure data structures, validation logic, and DB-backed request building using
//! the in-memory SQLite test pool from `common`.

mod common;

use std::path::Path;

use conduit_desktop::{
    db::repository::{conversations, event_log, messages, tool_calls},
    paths::AppPaths,
    stream_manager::{CompletedToolCall, CompletionDelivery, RoundOutcome, StreamManager},
    validation,
};
use provider_core::schema::{
    AgentGuardrails, Message, MessagePart, MessagePartKind, MessageRole, ProviderEvent,
    ProviderRequest, ToolCallRecord, ToolCallStatus, WebSearchDefaults,
};
use serde_json::json;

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

// ─── RoundOutcome ─────────────────────────────────────────────────────────

#[test]
fn round_outcome_default_is_well_formed() {
    let outcome = RoundOutcome::default();
    assert!(
        outcome.completed_tool_calls.is_empty(),
        "default must have no completed tool calls"
    );
    assert!(!outcome.finished_normally, "default must not be finished");
    assert!(
        outcome.error_message.is_none(),
        "default must have no error"
    );
    assert!(outcome.usage.is_none(), "default must have no usage");
}

#[test]
fn round_outcome_with_error() {
    let outcome = RoundOutcome {
        completed_tool_calls: Vec::new(),
        finished_normally: false,
        produced_text: false,
        hosted_web: false,
        error_message: Some("provider unavailable".to_string()),
        error_forwarded: false,
        usage: None,
        completion_event: None,
        round_text: String::new(),
        round_reasoning: String::new(),
        aborted: false,
        listener_closed: false,
        hit_output_limit: false,
        output_limit: None,
        withheld_error: None,
    };
    assert_eq!(
        outcome.error_message.as_deref(),
        Some("provider unavailable")
    );
    assert!(!outcome.finished_normally);
}

#[test]
fn round_outcome_with_tool_calls() {
    let calls = vec![CompletedToolCall {
        tool_call_id: "call-1".into(),
        tool_id: Some("search".into()),
        name: "search".into(),
        arguments: json!({"q": "test"}),
    }];
    let outcome = RoundOutcome {
        completed_tool_calls: calls.clone(),
        finished_normally: true,
        produced_text: false,
        hosted_web: false,
        error_message: None,
        error_forwarded: false,
        usage: None,
        completion_event: None,
        round_text: String::new(),
        round_reasoning: String::new(),
        aborted: false,
        listener_closed: false,
        hit_output_limit: false,
        output_limit: None,
        withheld_error: None,
    };
    assert_eq!(outcome.completed_tool_calls.len(), 1);
    assert_eq!(outcome.completed_tool_calls[0].tool_call_id, "call-1");
    assert!(outcome.finished_normally);
}

// ─── Turn completion delivery ─────────────────────────────────────────────
//
// The UI treats `MessageComplete` as end-of-turn: it settles the stream and
// discards everything after it. A multi-round agent turn emits one per round,
// so forwarding the first one made the UI drop the model's final answer — it
// was generated and persisted, but never displayed. `CompletionDelivery`
// withholds each round's completion so the loop can emit exactly one.

#[test]
fn completion_delivery_distinguishes_the_two_paths() {
    assert_ne!(CompletionDelivery::Immediate, CompletionDelivery::Deferred);
}

#[test]
fn round_outcome_carries_a_withheld_completion() {
    let completion = ProviderEvent::MessageComplete {
        request_id: "req-1".into(),
        index: 0,
        finish_reason: "stop".into(),
    };
    let outcome = RoundOutcome {
        completed_tool_calls: Vec::new(),
        finished_normally: true,
        produced_text: false,
        hosted_web: false,
        error_message: None,
        error_forwarded: false,
        usage: None,
        completion_event: Some(completion.clone()),
        round_text: String::new(),
        round_reasoning: String::new(),
        aborted: false,
        listener_closed: false,
        hit_output_limit: false,
        output_limit: None,
        withheld_error: None,
    };
    assert_eq!(outcome.completion_event, Some(completion));
}

#[test]
fn round_outcome_default_withholds_nothing() {
    // The `Immediate` path forwards its own completion, so nothing is owed.
    assert!(RoundOutcome::default().completion_event.is_none());
}

// ─── CompletedToolCall ────────────────────────────────────────────────────

#[test]
fn completed_tool_call_round_trip() {
    let call = CompletedToolCall {
        tool_call_id: "call-abc".into(),
        tool_id: Some("my_tool".into()),
        name: "my_tool".into(),
        arguments: json!({"key": "value", "count": 42}),
    };
    assert_eq!(call.tool_call_id, "call-abc");
    assert_eq!(call.name, "my_tool");
    assert_eq!(call.arguments["key"], "value");
    assert_eq!(call.arguments["count"], 42);
}

#[test]
fn completed_tool_call_without_tool_id() {
    let call = CompletedToolCall {
        tool_call_id: "call-xyz".into(),
        tool_id: None,
        name: "".into(),
        arguments: json!(null),
    };
    assert!(call.tool_id.is_none());
    assert!(call.name.is_empty());
}

// ─── build_continuation_request — empty / edge cases ─────────────────────

#[tokio::test]
async fn build_continuation_request_with_no_tool_calls_produces_no_tool_message() {
    // When there are no tool calls to continue from (empty completed_calls),
    // the continuation request should still be valid but won't have a tool
    // message part. This tests the case where the agent loop calls
    // build_continuation_request with an empty slice.
    let pool = common::setup_pool().await;
    let conversation_id = "conv-empty-calls";
    let request_id = "req-empty-calls";
    conversations::ensure_exists(&pool, conversation_id)
        .await
        .unwrap();

    // Seed a user message
    let user_msg = Message {
        id: "user-msg".into(),
        conversation_id: conversation_id.into(),
        role: MessageRole::User,
        author_label: None,
        provider_message_id: None,
        request_id: None,
        interrupted_at: None,
        metadata: None,
        parts: vec![MessagePart {
            id: "user-msg/p0".into(),
            message_id: "user-msg".into(),
            index: 0,
            kind: MessagePartKind::Text,
            content: Some("Hello".into()),
            mime_type: None,
            tool_call_id: None,
            artifact_id: None,
            attachment_id: None,
            blob_ref: None,
            metadata: None,
            created_at: "2026-06-27T00:00:00Z".into(),
        }],
        created_at: "2026-06-27T00:00:00Z".into(),
    };
    messages::persist_request_messages(&pool, &[user_msg])
        .await
        .unwrap();

    // Seed an assistant round (no tool calls — just a text response)
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::MessageStart {
            request_id: request_id.into(),
            index: 0,
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::ContentBlockStart {
            request_id: request_id.into(),
            block_id: "block-0".into(),
            index: 0,
            block_kind: "text".into(),
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::ContentDelta {
            request_id: request_id.into(),
            block_id: "block-0".into(),
            index: 1,
            content: "Sure, here's the answer.".into(),
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::MessageComplete {
            request_id: request_id.into(),
            index: 2,
            finish_reason: "end_turn".into(),
        },
    )
    .await
    .unwrap();

    let state = {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        conduit_desktop::state::AppState::test_instance(pool.clone(), paths)
    };

    let prev_request = ProviderRequest {
        request_id: request_id.into(),
        conversation_id: conversation_id.into(),
        model_id: "test-model".into(),
        messages: vec![],
        system_prompt: None,
        developer_prompt: None,
        attachments: None,
        tool_definitions: Vec::new(),
        generation_controls: None,
        response_format: None,
        web_search: None,
        continue_message_id: None,
    };

    let continuation = StreamManager::new()
        .build_continuation_request(&state, &prev_request, &[])
        .await;

    // With no tool calls, the continuation builder should still succeed.
    // It will produce a request with the assistant text but no tool message.
    let continuation =
        continuation.expect("build_continuation_request should succeed with empty calls");
    assert_ne!(
        continuation.request_id, request_id,
        "continuation request_id must be fresh"
    );
    assert_eq!(continuation.conversation_id, conversation_id);
    // There should be no tool-role message since no tool calls were made
    let tool_messages: Vec<&Message> = continuation
        .messages
        .iter()
        .filter(|m| m.role == MessageRole::Tool)
        .collect();
    assert!(
        tool_messages.is_empty(),
        "no tool messages expected when there are no completed tool calls"
    );
}

#[tokio::test]
async fn build_continuation_request_with_no_tool_results_uses_fallback_message() {
    // When a tool call has Completed status but no tool_result row exists,
    // the continuation should use the fallback message.
    let pool = common::setup_pool().await;
    let conversation_id = "conv-no-result";
    let request_id = "req-no-result";
    conversations::ensure_exists(&pool, conversation_id)
        .await
        .unwrap();

    let user_msg = Message {
        id: "user-msg2".into(),
        conversation_id: conversation_id.into(),
        role: MessageRole::User,
        author_label: None,
        provider_message_id: None,
        request_id: None,
        interrupted_at: None,
        metadata: None,
        parts: vec![MessagePart {
            id: "user-msg2/p0".into(),
            message_id: "user-msg2".into(),
            index: 0,
            kind: MessagePartKind::Text,
            content: Some("search".into()),
            mime_type: None,
            tool_call_id: None,
            artifact_id: None,
            attachment_id: None,
            blob_ref: None,
            metadata: None,
            created_at: "2026-06-27T00:00:00Z".into(),
        }],
        created_at: "2026-06-27T00:00:00Z".into(),
    };
    messages::persist_request_messages(&pool, &[user_msg])
        .await
        .unwrap();

    // Seed an assistant round with tool_calls finish_reason
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::MessageStart {
            request_id: request_id.into(),
            index: 0,
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::ContentBlockStart {
            request_id: request_id.into(),
            block_id: "block-0".into(),
            index: 0,
            block_kind: "text".into(),
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::ContentDelta {
            request_id: request_id.into(),
            block_id: "block-0".into(),
            index: 1,
            content: "Let me search.".into(),
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::MessageComplete {
            request_id: request_id.into(),
            index: 2,
            finish_reason: "tool_calls".into(),
        },
    )
    .await
    .unwrap();

    // Insert a tool call with Completed status but NO tool_result row
    tool_calls::insert_tool_call(
        &pool,
        &ToolCallRecord {
            id: "call-no-result".into(),
            tool_id: "search".into(),
            request_id: request_id.into(),
            status: ToolCallStatus::Completed,
            arguments: Some(json!({"q": "test"})),
            result: None,
            error: None,
            approved_at: None,
            completed_at: Some("2026-06-27T00:00:01Z".into()),
        },
    )
    .await
    .unwrap();

    let state = {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        conduit_desktop::state::AppState::test_instance(pool.clone(), paths)
    };

    let prev_request = ProviderRequest {
        request_id: request_id.into(),
        conversation_id: conversation_id.into(),
        model_id: "test-model".into(),
        messages: vec![],
        system_prompt: None,
        developer_prompt: None,
        attachments: None,
        tool_definitions: Vec::new(),
        generation_controls: None,
        response_format: None,
        web_search: None,
        continue_message_id: None,
    };

    let continuation = StreamManager::new()
        .build_continuation_request(&state, &prev_request, &[])
        .await
        .expect("build_continuation_request should succeed");

    let tool = continuation
        .messages
        .iter()
        .find(|m| m.role == MessageRole::Tool)
        .expect("should have a tool message");
    assert_eq!(
        tool.parts[0].content.as_deref(),
        Some("Tool executed but no output was recorded."),
        "fallback message expected when tool_result row is missing"
    );
}

// ─── Tool result truncation ───────────────────────────────────────────────

#[tokio::test]
async fn tool_result_truncation_works_for_large_outputs() {
    // The `build_continuation_request` method truncates tool results at
    // 50,000 characters. We test this by inserting a very large tool result
    // and verifying the continuation content is truncated with the suffix.
    let pool = common::setup_pool().await;
    let conversation_id = "conv-trunc";
    let request_id = "req-trunc";
    conversations::ensure_exists(&pool, conversation_id)
        .await
        .unwrap();

    let user_msg = Message {
        id: "user-trunc".into(),
        conversation_id: conversation_id.into(),
        role: MessageRole::User,
        author_label: None,
        provider_message_id: None,
        request_id: None,
        interrupted_at: None,
        metadata: None,
        parts: vec![MessagePart {
            id: "user-trunc/p0".into(),
            message_id: "user-trunc".into(),
            index: 0,
            kind: MessagePartKind::Text,
            content: Some("fetch large data".into()),
            mime_type: None,
            tool_call_id: None,
            artifact_id: None,
            attachment_id: None,
            blob_ref: None,
            metadata: None,
            created_at: "2026-06-27T00:00:00Z".into(),
        }],
        created_at: "2026-06-27T00:00:00Z".into(),
    };
    messages::persist_request_messages(&pool, &[user_msg])
        .await
        .unwrap();

    // Seed an assistant round
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::MessageStart {
            request_id: request_id.into(),
            index: 0,
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::ContentBlockStart {
            request_id: request_id.into(),
            block_id: "block-0".into(),
            index: 0,
            block_kind: "text".into(),
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::ContentDelta {
            request_id: request_id.into(),
            block_id: "block-0".into(),
            index: 1,
            content: "Fetching data.".into(),
        },
    )
    .await
    .unwrap();
    event_log::append_and_apply(
        &pool,
        conversation_id,
        request_id,
        &ProviderEvent::MessageComplete {
            request_id: request_id.into(),
            index: 2,
            finish_reason: "tool_calls".into(),
        },
    )
    .await
    .unwrap();

    // Insert a tool call with a very large result (60K chars)
    tool_calls::insert_tool_call(
        &pool,
        &ToolCallRecord {
            id: "call-large".into(),
            tool_id: "fetch_data".into(),
            request_id: request_id.into(),
            status: ToolCallStatus::Completed,
            arguments: Some(json!({"size": "large"})),
            result: None,
            error: None,
            approved_at: None,
            completed_at: Some("2026-06-27T00:00:01Z".into()),
        },
    )
    .await
    .unwrap();

    // Create a large string: 60,000 characters
    let large_content = "A".repeat(60_000);
    tool_calls::insert_tool_result(
        &pool,
        &conduit_desktop::encryption::Encryption::off(),
        "call-large",
        &json!(large_content),
        false,
    )
    .await
    .unwrap();

    let state = {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        conduit_desktop::state::AppState::test_instance(pool.clone(), paths)
    };

    let prev_request = ProviderRequest {
        request_id: request_id.into(),
        conversation_id: conversation_id.into(),
        model_id: "test-model".into(),
        messages: vec![],
        system_prompt: None,
        developer_prompt: None,
        attachments: None,
        tool_definitions: Vec::new(),
        generation_controls: None,
        response_format: None,
        web_search: None,
        continue_message_id: None,
    };

    let continuation = StreamManager::new()
        .build_continuation_request(&state, &prev_request, &[])
        .await
        .expect("build_continuation_request should succeed");

    let tool = continuation
        .messages
        .iter()
        .find(|m| m.role == MessageRole::Tool)
        .expect("should have a tool message");

    let content = tool.parts[0]
        .content
        .as_deref()
        .expect("tool result should have content");

    // The content should be truncated: 50K chars + truncation suffix.
    // The tool result is stored as a JSON Value (`Value::String("AAAA...")`).
    // When `latest_tool_result` returns it, `value.to_string()` produces a
    // JSON-encoded string with surrounding double quotes, so the raw content
    // starts with `"` followed by A's.
    assert!(
        content.len() < 60_000,
        "large tool result should be truncated (len={})",
        content.len()
    );
    assert!(
        content.contains("truncated at 50,000"),
        "truncated content should mention the truncation: got {}",
        content
    );
    // The content should contain the original data (JSON-encoded)
    assert!(
        content.contains("AAAAA"),
        "truncated content should contain original data"
    );
}

// ─── Validation function integration tests ────────────────────────────────

#[test]
fn validate_agent_guardrails_rejects_negative_steps() {
    let guardrails = AgentGuardrails {
        max_steps: 0,
        ..AgentGuardrails::default()
    };
    let err = validation::validate_agent_guardrails(&guardrails).unwrap_err();
    assert_eq!(err.code, "error.validation.agentMaxStepsRange");
    assert!(
        err.fallback.contains("max_steps"),
        "must mention max_steps: {}",
        err.fallback
    );
}

#[test]
fn validate_agent_guardrails_rejects_excessive_steps() {
    let guardrails = AgentGuardrails {
        max_steps: 99,
        ..AgentGuardrails::default()
    };
    let err = validation::validate_agent_guardrails(&guardrails).unwrap_err();
    assert_eq!(err.code, "error.validation.agentMaxStepsRange");
    assert!(
        err.fallback.contains("50"),
        "must mention max bound: {}",
        err.fallback
    );
    assert_eq!(err.params.get("max").map(String::as_str), Some("50"));
}

#[test]
fn validate_agent_guardrails_rejects_low_wall_clock() {
    let guardrails = AgentGuardrails {
        wall_clock_budget_secs: 10,
        ..AgentGuardrails::default()
    };
    let err = validation::validate_agent_guardrails(&guardrails).unwrap_err();
    assert_eq!(err.code, "error.validation.agentWallClockRange");
    assert!(
        err.fallback.contains("wall_clock_budget_secs"),
        "must mention wall_clock: {}",
        err.fallback
    );
}

#[test]
fn validate_agent_guardrails_rejects_high_wall_clock() {
    let guardrails = AgentGuardrails {
        wall_clock_budget_secs: 9999,
        ..AgentGuardrails::default()
    };
    let err = validation::validate_agent_guardrails(&guardrails).unwrap_err();
    assert_eq!(err.code, "error.validation.agentWallClockRange");
    assert!(
        err.fallback.contains("wall_clock_budget_secs"),
        "must mention wall_clock: {}",
        err.fallback
    );
}

#[test]
fn validate_agent_guardrails_accepts_minimum_values() {
    let guardrails = AgentGuardrails {
        max_steps: 1,
        wall_clock_budget_secs: 30,
        finish_after_document_write: None,
        notify_when_done: None,
        handoff_agents: Vec::new(),
        parallel_helpers: 1,
    };
    validation::validate_agent_guardrails(&guardrails).expect("minimum values should pass");
}

#[test]
fn validate_agent_guardrails_accepts_maximum_values() {
    let guardrails = AgentGuardrails {
        max_steps: 50,
        wall_clock_budget_secs: 1800,
        finish_after_document_write: None,
        notify_when_done: None,
        handoff_agents: Vec::new(),
        parallel_helpers: 4,
    };
    validation::validate_agent_guardrails(&guardrails).expect("maximum values should pass");
}

// Note: `validate_web_search_domain` is a private function in `validation.rs`.
// It is tested indirectly through `validate_web_search_defaults` which is public.
// The following tests exercise the public validation path.

#[test]
fn validate_web_search_defaults_rejects_empty_domain_via_public_api() {
    let defaults = WebSearchDefaults {
        allowed_domains: vec!["".into()],
        ..WebSearchDefaults::default()
    };
    let err = validation::validate_web_search_defaults(&defaults).unwrap_err();
    assert_eq!(err.code, "error.validation.webSearchDomainEmpty");
    assert!(
        err.fallback.contains("empty"),
        "empty domain must be rejected: {}",
        err.fallback
    );
}

#[test]
fn validate_web_search_defaults_rejects_domain_without_dot_via_public_api() {
    let defaults = WebSearchDefaults {
        blocked_domains: vec!["localhost".into()],
        ..WebSearchDefaults::default()
    };
    let err = validation::validate_web_search_defaults(&defaults).unwrap_err();
    assert_eq!(err.code, "error.validation.webSearchDomainNoDot");
    assert!(
        err.fallback.contains("at least one '.'"),
        "domain without dot must be rejected: {}",
        err.fallback
    );
}

#[test]
fn validate_web_search_defaults_rejects_http_prefix_domain() {
    let defaults = WebSearchDefaults {
        allowed_domains: vec!["https://example.com".into()],
        ..WebSearchDefaults::default()
    };
    let err = validation::validate_web_search_defaults(&defaults).unwrap_err();
    assert_eq!(err.code, "error.validation.webSearchDomainPrefix");
    assert!(
        err.fallback.contains("http(s)://"),
        "http-prefixed domain must be rejected: {}",
        err.fallback
    );
}

#[test]
fn validate_web_search_defaults_accepts_valid_domains() {
    let defaults = WebSearchDefaults {
        allowed_domains: vec![
            "pubmed.ncbi.nlm.nih.gov".into(),
            "example.com".into(),
            "my-site.co.uk".into(),
        ],
        blocked_domains: vec!["bad-site.com".into()],
        ..WebSearchDefaults::default()
    };
    validation::validate_web_search_defaults(&defaults).expect("valid domains should pass");
}

#[test]
fn validate_web_search_defaults_rejects_over_100_entries() {
    let domains: Vec<String> = (0..101).map(|i| format!("host{i}.example.com")).collect();
    let defaults = WebSearchDefaults {
        allowed_domains: domains,
        ..WebSearchDefaults::default()
    };
    let err = validation::validate_web_search_defaults(&defaults).unwrap_err();
    assert_eq!(err.code, "error.validation.webSearchAllowedDomainsCap");
    assert!(
        err.fallback.contains("100-entry"),
        "too many entries must be rejected: {}",
        err.fallback
    );
}

// ─── StreamManager construction ───────────────────────────────────────────

#[test]
fn stream_manager_default_impl_works() {
    // `Default` for StreamManager delegates to `new()` — constructing it must
    // not panic and must be usable for `build_continuation_request` (the
    // `StreamManager::new()` calls throughout the async tests above already
    // exercise this path; this test pins the Default impl explicitly).
    let manager = StreamManager::default();
    let _ = &manager;
}

// ---------------------------------------------------------------------------
// A turn always terminates, and only runs tools it asked for.
//
// These pin the two halves of a hang seen in the running app: a web-search turn
// that showed "Continuing…" and spun for 368s against a 300s budget with zero
// tokens, having emitted no terminal event at all.
// ---------------------------------------------------------------------------

fn call(name: &str, id: &str) -> CompletedToolCall {
    CompletedToolCall {
        tool_call_id: id.to_string(),
        tool_id: Some(name.to_string()),
        name: name.to_string(),
        arguments: json!({}),
    }
}

fn tool_def(name: &str) -> provider_core::schema::ToolDefinition {
    provider_core::schema::ToolDefinition {
        tool_id: name.to_string(),
        name: name.to_string(),
        description: String::new(),
        input_schema: json!({"type": "object", "properties": {}}),
        permission_level: None,
        display_group: None,
        tenant_scope: None,
        kind: None,
        host_config: None,
    }
}

#[test]
fn runs_only_tool_calls_the_request_declared() {
    let (runnable, undeclared) = conduit_desktop::stream_manager::partition_declared_tool_calls(
        vec![call("write_document", "c1"), call("calculator", "c2")],
        &[tool_def("write_document")],
    );
    assert_eq!(runnable.len(), 1);
    assert_eq!(runnable[0].name, "write_document");
    assert_eq!(
        undeclared.len(),
        1,
        "calculator was never offered this turn"
    );
    assert_eq!(undeclared[0].name, "calculator");
}

/// The live bug. OpenAI's provider-hosted search reports a completed
/// `web_search` call; the renderer never offers `web_search` as a client tool
/// on hosted turns. Executing it re-ran a search the provider had already done
/// and produced a continuation the Responses API had to reject.
#[test]
fn a_provider_hosted_search_is_not_executed_locally() {
    let (runnable, undeclared) = conduit_desktop::stream_manager::partition_declared_tool_calls(
        vec![call("web_search", "ws_68f0c1")],
        // What a document turn actually declares — no web_search.
        &[tool_def("write_document"), tool_def("current_time")],
    );
    assert!(
        runnable.is_empty(),
        "a hosted search must not dispatch to the local builtin of the same name"
    );
    assert_eq!(undeclared.len(), 1);
}

/// Local DuckDuckGo turns *do* declare `web_search`, so partition must run it.
#[test]
fn a_declared_local_web_search_is_runnable() {
    let (runnable, undeclared) = conduit_desktop::stream_manager::partition_declared_tool_calls(
        vec![call("web_search", "ws_local_1"), call("calculator", "c1")],
        &[
            tool_def("web_search"),
            tool_def("web_fetch"),
            tool_def("current_time"),
        ],
    );
    assert_eq!(runnable.len(), 1);
    assert_eq!(runnable[0].name, "web_search");
    assert_eq!(undeclared.len(), 1);
    assert_eq!(undeclared[0].name, "calculator");
}

#[test]
fn declaring_nothing_runs_nothing() {
    let (runnable, undeclared) = conduit_desktop::stream_manager::partition_declared_tool_calls(
        vec![call("clipboard_read", "c1")],
        &[],
    );
    assert!(
        runnable.is_empty(),
        "a registered builtin is not an offered one"
    );
    assert_eq!(undeclared.len(), 1);
}

// ---------------------------------------------------------------------------
// Tool search: deferred connector tools are declared only once found.
// ---------------------------------------------------------------------------

async fn tracker_catalog() -> conduit_desktop::connector_runtime::catalog::ConnectorToolCatalog {
    let pool = common::setup_pool().await;
    common::seed_connector_tools(
        &pool,
        "tracker",
        "Issue Tracker",
        &[
            ("create_issue", "Open a new issue in a project."),
            ("close_issue", "Close an issue."),
            ("list_projects", "List the projects you can see."),
        ],
    )
    .await;
    common::seed_connector_tools(
        &pool,
        "calendar",
        "Team Calendar",
        &[("list_events", "Upcoming meetings on a day.")],
    )
    .await;
    conduit_desktop::connector_runtime::catalog::load_connector_tool_catalog(&pool)
        .await
        .expect("catalog loads")
}

/// What a chat over the threshold declares: built-ins plus `search_tools`,
/// none of the connector tools.
fn deferred_turn_tools() -> Vec<provider_core::schema::ToolDefinition> {
    vec![tool_def("current_time"), tool_def("search_tools")]
}

#[tokio::test]
async fn a_tool_found_by_search_tools_runs_in_the_next_round() {
    use conduit_desktop::connector_runtime::catalog::{
        found_tool_definitions, search_tools_output,
    };
    use conduit_desktop::stream_manager::{load_found_tools, partition_declared_tool_calls};

    let catalog = tracker_catalog().await;
    let mut declared = deferred_turn_tools();

    // Round 1: the model searches.
    let output = search_tools_output(&catalog, "create an issue", 8);
    assert_eq!(output["tools"][0]["name"], "Issue_Tracker__create_issue");
    assert_eq!(output["tools"][0]["connector"], "Issue Tracker");
    assert_eq!(
        output["tools"][0]["summary"],
        "Open a new issue in a project."
    );
    load_found_tools(&mut declared, found_tool_definitions(&catalog, &output));
    // Loading the same tools again does not declare them twice.
    load_found_tools(&mut declared, found_tool_definitions(&catalog, &output));
    assert_eq!(
        declared
            .iter()
            .filter(|d| d.name == "Issue_Tracker__create_issue")
            .count(),
        1
    );

    // Round 2: the found tool is declared, so it runs.
    let (runnable, undeclared) =
        partition_declared_tool_calls(vec![call("Issue_Tracker__create_issue", "c2")], &declared);
    assert_eq!(runnable.len(), 1);
    assert!(undeclared.is_empty());
}

#[tokio::test]
async fn a_deferred_tool_never_loaded_is_still_dropped() {
    use conduit_desktop::connector_runtime::catalog::{
        found_tool_definitions, search_tools_output,
    };
    use conduit_desktop::stream_manager::{load_found_tools, partition_declared_tool_calls};

    let catalog = tracker_catalog().await;
    assert!(
        catalog
            .tool_definitions
            .iter()
            .any(|d| d.name == "Team_Calendar__list_events"),
        "the tool exists in the full catalog"
    );
    let mut declared = deferred_turn_tools();
    let output = search_tools_output(&catalog, "create issue", 8);
    load_found_tools(&mut declared, found_tool_definitions(&catalog, &output));

    // A calendar tool nobody searched for stays undeclared and is dropped.
    let (runnable, undeclared) =
        partition_declared_tool_calls(vec![call("Team_Calendar__list_events", "c1")], &declared);
    assert!(runnable.is_empty());
    assert_eq!(undeclared.len(), 1);
}

#[tokio::test]
async fn a_search_with_no_matches_returns_the_connector_names() {
    use conduit_desktop::connector_runtime::catalog::{
        found_tool_definitions, search_tools_output,
    };

    let catalog = tracker_catalog().await;
    let output = search_tools_output(&catalog, "weather forecast", 8);
    assert_eq!(output["ok"], true);
    assert_eq!(output["tools"], json!([]));
    assert_eq!(
        output["connectors"],
        json!(["Issue Tracker", "Team Calendar"])
    );
    assert!(found_tool_definitions(&catalog, &output).is_empty());
}

/// Only the mid-stream error path puts an `Error` on the channel. The other
/// four return before touching it, so the loop owes the terminal event; without
/// it the backend goes silent and the renderer waits forever.
#[test]
fn a_round_error_that_was_never_forwarded_still_terminates_the_turn() {
    let event = conduit_desktop::stream_manager::terminal_event_for_round_error(
        "req-1",
        "HTTP 400: no tool call for that id".to_string(),
        false,
    );
    match event {
        Some(ProviderEvent::Error { request_id, error }) => {
            assert_eq!(request_id, "req-1");
            assert!(
                error.message.contains("400"),
                "the provider's reason must survive"
            );
        }
        other => panic!("expected a terminal Error, got {other:?}"),
    }
}

#[test]
fn a_round_error_already_forwarded_is_not_sent_twice() {
    assert!(
        conduit_desktop::stream_manager::terminal_event_for_round_error(
            "req-1",
            "stream died".to_string(),
            true,
        )
        .is_none(),
        "the mid-stream path already delivered one; a second would be a duplicate"
    );
}

/// The four early returns build their outcome with `..Default::default()`, so
/// the default is what decides whether they are treated as having forwarded.
#[test]
fn an_unforwarded_error_is_the_default() {
    assert!(
        !RoundOutcome::default().error_forwarded,
        "defaulting to true would silently reinstate the hang"
    );
}

// ---------------------------------------------------------------------------
// A turn that ends having produced nothing must say so.
//
// Dropping a provider-hosted `web_search` is correct — it is a record that the
// provider already searched, not a request for us to search. But the loop's
// next check reads an empty runnable list as "the assistant produced a final
// answer", and when the round also produced no text that reading is false.
// Observed live: the response ends `stop` after two `ws_…` search items with no
// message item, and the user gets a search block, no answer, and no error.
// ---------------------------------------------------------------------------

#[test]
fn a_turn_whose_only_output_was_discarded_is_reported() {
    assert!(
        conduit_desktop::stream_manager::round_produced_nothing(
            false,
            &[],
            &[call("web_search", "ws_68f0c1")],
        ),
        "no text and nothing runnable is not a final answer"
    );
}

#[test]
fn a_turn_that_answered_is_not_reported() {
    assert!(
        !conduit_desktop::stream_manager::round_produced_nothing(
            true,
            &[],
            &[call("web_search", "ws_68f0c1")],
        ),
        "the model searched and then answered; that is the normal hosted-search turn"
    );
}

/// The ordinary end of an agent turn: text, no tool calls, nothing dropped.
#[test]
fn a_plain_final_answer_is_not_reported() {
    assert!(!conduit_desktop::stream_manager::round_produced_nothing(
        true,
        &[],
        &[]
    ));
}

/// A round with work still to do is not an empty turn, whatever else it did.
#[test]
fn a_round_with_runnable_tools_is_not_reported() {
    assert!(
        !conduit_desktop::stream_manager::round_produced_nothing(
            false,
            &[call("write_document", "c1")],
            &[call("web_search", "ws_1")],
        ),
        "the turn continues; the document tool has not run yet"
    );
}

/// A silent round that asked for nothing at all is a different event, and one
/// this message could not honestly explain.
#[test]
fn a_silent_round_that_dropped_nothing_is_left_alone() {
    assert!(!conduit_desktop::stream_manager::round_produced_nothing(
        false,
        &[],
        &[]
    ));
}

/// "Something went wrong" is not actionable. The tool whose output was
/// discarded is the one fact that explains the blank answer.
#[test]
fn the_empty_turn_message_names_the_discarded_tool() {
    let msg = conduit_desktop::stream_manager::empty_turn_message(&[
        call("web_search", "ws_1"),
        call("web_search", "ws_2"),
    ]);
    assert!(msg.contains("web_search"), "got: {msg}");
    assert_eq!(
        msg.matches("web_search").count(),
        1,
        "two calls to one tool is one name, not a repeated list: {msg}"
    );
    assert!(
        msg.contains("Settings"),
        "the user needs a way out, not just a diagnosis: {msg}"
    );
}

/// Live, GLM called `write_html_document` on a turn that did not offer it and
/// was told the provider had run a hosted tool, and to turn off web search.
/// Neither was true.
#[test]
fn the_empty_turn_message_for_an_unoffered_app_tool_does_not_blame_the_provider() {
    let msg = conduit_desktop::stream_manager::empty_turn_message(&[call(
        "write_html_document",
        "call_1",
    )]);
    assert!(msg.contains("write_html_document"), "got: {msg}");
    assert!(!msg.contains("hosted"), "got: {msg}");
    assert!(!msg.contains("web search"), "got: {msg}");
    assert!(msg.contains("Ask again"), "got: {msg}");
}

// ---------------------------------------------------------------------------
// Document-create thrash clamps (create + search turns)
// ---------------------------------------------------------------------------

fn write_html_create(id: &str) -> CompletedToolCall {
    CompletedToolCall {
        tool_call_id: id.to_string(),
        tool_id: Some("write_html_document".to_string()),
        name: "write_html_document".to_string(),
        arguments: json!({ "html": "<p>hi</p>", "title": "News" }),
    }
}

fn write_html_upsert(id: &str, artifact_id: &str) -> CompletedToolCall {
    CompletedToolCall {
        tool_call_id: id.to_string(),
        tool_id: Some("write_html_document".to_string()),
        name: "write_html_document".to_string(),
        arguments: json!({
            "html": "<p>hi</p>",
            "artifact_id": artifact_id,
        }),
    }
}

#[test]
fn parallel_new_document_creates_keep_only_the_first() {
    use conduit_desktop::stream_manager::{classify_document_create_clamps, CreateClampAction};
    let actions = classify_document_create_clamps(
        &[
            write_html_create("c1"),
            write_html_create("c2"),
            write_html_create("c3"),
            call("current_time", "t1"),
        ],
        0,
    );
    assert_eq!(
        actions,
        vec![
            CreateClampAction::Run,
            CreateClampAction::RejectParallel,
            CreateClampAction::RejectParallel,
            CreateClampAction::Run,
        ]
    );
}

#[test]
fn write_with_artifact_id_is_not_a_parallel_create() {
    use conduit_desktop::stream_manager::{
        classify_document_create_clamps, is_new_document_create, CreateClampAction,
    };
    assert!(!is_new_document_create(&write_html_upsert("u1", "art-1")));
    let actions = classify_document_create_clamps(
        &[write_html_create("c1"), write_html_upsert("u1", "art-1")],
        0,
    );
    assert_eq!(
        actions,
        vec![CreateClampAction::Run, CreateClampAction::Run]
    );
}

#[test]
fn turn_create_cap_rejects_further_creates() {
    use conduit_desktop::stream_manager::{
        classify_document_create_clamps, CreateClampAction, MAX_DOCUMENT_CREATES_PER_TURN,
    };
    assert_eq!(MAX_DOCUMENT_CREATES_PER_TURN, 2);
    let actions = classify_document_create_clamps(&[write_html_create("c1")], 2);
    assert_eq!(actions, vec![CreateClampAction::RejectTurnCap]);

    // One create already done: allow one more this round, then parallel siblings reject.
    let actions =
        classify_document_create_clamps(&[write_html_create("c1"), write_html_create("c2")], 1);
    assert_eq!(
        actions,
        vec![CreateClampAction::Run, CreateClampAction::RejectParallel,]
    );
}

#[test]
fn after_create_write_tools_are_stripped_from_continuations() {
    use conduit_desktop::stream_manager::narrow_tools_after_document_create;
    let narrowed = narrow_tools_after_document_create(&[
        tool_def("write_html_document"),
        tool_def("edit_html_document"),
        tool_def("current_time"),
        tool_def("export_document"),
        tool_def("write_markdown_document"),
    ]);
    let names: Vec<&str> = narrowed.iter().map(|t| t.name.as_str()).collect();
    assert!(!names.contains(&"write_html_document"));
    assert!(!names.contains(&"write_markdown_document"));
    assert!(names.contains(&"edit_html_document"));
    assert!(names.contains(&"current_time"));
    assert!(names.contains(&"export_document"));
}

#[test]
fn web_search_turn_cap_rejects_fourth_call() {
    use conduit_desktop::stream_manager::{classify_web_tool_clamps, MAX_WEB_SEARCH_PER_TURN};
    assert_eq!(MAX_WEB_SEARCH_PER_TURN, 3);
    let calls = vec![
        call("web_search", "ws1"),
        call("web_search", "ws2"),
        call("web_search", "ws3"),
        call("web_search", "ws4"),
        call("calculator", "c1"),
    ];
    let rejects = classify_web_tool_clamps(&calls, 0, 0, MAX_WEB_SEARCH_PER_TURN);
    assert!(rejects[0].is_none());
    assert!(rejects[1].is_none());
    assert!(rejects[2].is_none());
    assert!(
        rejects[3].is_some_and(|m| m.contains("maximum number of web_search")),
        "fourth search must refuse: {:?}",
        rejects[3]
    );
    assert!(rejects[4].is_none(), "non-web tools still run");
}

#[test]
fn web_search_cap_counts_prior_rounds() {
    use conduit_desktop::stream_manager::classify_web_tool_clamps;
    let rejects = classify_web_tool_clamps(&[call("web_search", "ws1")], 3, 0, 3);
    assert!(rejects[0].is_some());
}

#[test]
fn web_fetch_cap_allows_a_dozen_pages_per_turn() {
    use conduit_desktop::stream_manager::{classify_web_tool_clamps, MAX_WEB_FETCH_PER_TURN};
    assert_eq!(MAX_WEB_FETCH_PER_TURN, 12);
    let calls: Vec<_> = (0..13)
        .map(|i| call("web_fetch", &format!("wf{i}")))
        .collect();
    let rejects = classify_web_tool_clamps(&calls, 0, 0, 3);
    assert!(rejects[..12].iter().all(Option::is_none));
    assert!(
        rejects[12].is_some_and(|m| m.contains("Do not call web_fetch again")),
        "{:?}",
        rejects[12]
    );
    // Prior rounds count too.
    assert!(classify_web_tool_clamps(&[call("web_fetch", "wf")], 0, 12, 3)[0].is_some());
    assert!(classify_web_tool_clamps(&[call("web_fetch", "wf")], 0, 11, 3)[0].is_none());
}

#[test]
fn real_search_backends_get_a_larger_search_cap() {
    use conduit_desktop::stream_manager::{
        classify_web_tool_clamps, max_web_searches_per_turn, MAX_WEB_SEARCH_PER_TURN,
        MAX_WEB_SEARCH_PER_TURN_FULL,
    };
    use provider_core::schema::LocalSearchBackend;
    assert_eq!(
        max_web_searches_per_turn(LocalSearchBackend::Duckduckgo),
        MAX_WEB_SEARCH_PER_TURN
    );
    for backend in [
        LocalSearchBackend::Exa,
        LocalSearchBackend::Tavily,
        LocalSearchBackend::Brave,
        LocalSearchBackend::Searxng,
        LocalSearchBackend::Aimlapi,
    ] {
        assert_eq!(
            max_web_searches_per_turn(backend),
            MAX_WEB_SEARCH_PER_TURN_FULL
        );
    }
    let cap = max_web_searches_per_turn(LocalSearchBackend::Exa);
    assert!(classify_web_tool_clamps(&[call("web_search", "ws")], 3, 0, cap)[0].is_none());
    assert!(classify_web_tool_clamps(&[call("web_search", "ws")], cap, 0, cap)[0].is_some());
}

#[test]
fn local_search_results_become_sources() {
    use conduit_desktop::stream_manager::local_search_sources;
    let output = serde_json::json!({
        "ok": true,
        "query": "q",
        "results": [
            { "title": "Rents", "snippet": "…", "url": "https://example.com/rents" },
            { "title": "No link", "snippet": "…", "url": "" },
            { "title": "Odd", "url": "javascript:alert(1)" },
            { "snippet": "untitled", "url": "https://example.org/" }
        ]
    });
    assert_eq!(
        local_search_sources(&output),
        vec![
            serde_json::json!({ "title": "Rents", "url": "https://example.com/rents" }),
            serde_json::json!({ "title": "", "url": "https://example.org/" }),
        ]
    );
    assert!(local_search_sources(&serde_json::json!({ "ok": false })).is_empty());
}

#[test]
fn tool_output_created_flag_detects_new_artifacts() {
    use conduit_desktop::stream_manager::tool_output_created_document;
    assert!(tool_output_created_document(
        &json!({ "ok": true, "created": true })
    ));
    assert!(!tool_output_created_document(
        &json!({ "ok": true, "created": false })
    ));
    assert!(!tool_output_created_document(&json!({ "ok": true })));
}

/// Live: "tic tac toe" said "Here's a complete game…", then called a tool named
/// `werkzeug\n</think><tool_call>current_time`, and the turn ended there — no
/// game and no error. Such a name is not a tool name.
#[test]
fn a_tool_name_is_an_identifier_not_leaked_markup() {
    use conduit_desktop::stream_manager::is_tool_name;
    for ok in [
        "write_html_document",
        "current_time",
        "mcp.github:list-issues",
    ] {
        assert!(is_tool_name(ok), "{ok}");
    }
    for bad in [
        "werkzeug\n</think><tool_call>current_time",
        "",
        "call me",
        "<tool_call>x",
    ] {
        assert!(!is_tool_name(bad), "{bad:?}");
    }
}
