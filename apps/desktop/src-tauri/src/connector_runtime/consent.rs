//! Consent *enforcement* — bridges the `mcp-runtime` consent policy with the
//! runtime's pending-decision registry and the IPC `ConsentPrompt` shape.
//!
//! Classification uses the connector's *live* tool declaration (a fresh
//! `tools/list`) so the consent tier always reflects what the connector
//! currently advertises, not a stale cache. Only a tool declared read-only (a
//! Conduit `permissionLevel` or the standard `readOnlyHint: true`) runs
//! without asking; an undeclared tool asks first.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use mcp_runtime::{
    consent::{classify, ConsentKind},
    protocol::{McpTool, PermissionLevel},
    redact, McpError,
};
use provider_core::schema::{ConsentDecision, ConsentPrompt};
use tokio::sync::oneshot;

use super::ActiveConnector;
use crate::db::repository::connectors as conn_repo;

/// The outcome of a consent check for a pending tool call. `Auto` means
/// proceed immediately; `Prompt` means the caller must surface the prompt,
/// await the user's `ConsentDecision`, and only proceed on `Approved`.
pub enum ConsentRequirement {
    Auto {
        level: PermissionLevel,
    },
    Prompt {
        prompt: Box<ConsentPrompt>,
        decision: oneshot::Receiver<ConsentDecision>,
    },
}

/// Pending consent decisions keyed by `tool_call_id`. The approve/deny IPC
/// command (M4.6) resolves a waiting `request_consent` call by sending on the
/// matching channel.
pub type PendingConsents = Arc<StdMutex<HashMap<String, oneshot::Sender<ConsentDecision>>>>;

/// Context needed to persist approval memory when the user approves with
/// "remember" (t1-2 M3).
#[derive(Debug, Clone)]
pub struct PendingConsentMeta {
    pub connector_version_id: String,
    pub tool_name: String,
    pub conversation_id: Option<String>,
    /// Live classification — Sensitive must never be remembered.
    pub permission_level: PermissionLevel,
    /// Asked in a chat where every call asks: nor may this answer be.
    pub every_time: bool,
}

pub type PendingConsentMetas = Arc<StdMutex<HashMap<String, PendingConsentMeta>>>;

/// A running connector's tool declarations right now (a fresh `tools/list`),
/// with the user's "only reads" marks applied to tools that declare nothing.
pub async fn list_live_tools(active: &Arc<ActiveConnector>) -> Result<Vec<McpTool>, McpError> {
    let mut tools = {
        let mut t = active.transport.lock().await;
        t.list_tools(&active.cancel).await?
    };
    if let Ok(marks) = active.read_only_marks.read() {
        for tool in tools.iter_mut().filter(|t| marks.contains(&t.name)) {
            tool.apply_user_read_only();
        }
    }
    Ok(tools)
}

/// Whether a tool declares that it only reads, so it runs without asking.
pub fn is_read_only(tool: &McpTool) -> bool {
    classify(tool).required == ConsentKind::Auto
}

/// Look up a tool's live declaration on a running connector.
pub async fn classify_live(
    active: &Arc<ActiveConnector>,
    tool_name: &str,
) -> Result<McpTool, McpError> {
    let tools = list_live_tools(active).await?;
    tools
        .into_iter()
        .find(|t| t.name == tool_name)
        .ok_or_else(|| {
            McpError::protocol(format!("tool '{tool_name}' not discovered by connector"))
        })
}

/// Build the prompt from an already-loaded definition (name + consent_copy).
pub fn build_prompt_with_def(
    connector_name: &str,
    consent_copy: Option<&str>,
    connector_version_id: &str,
    tool_call_id: &str,
    tool: &McpTool,
    arguments: &serde_json::Value,
) -> ConsentPrompt {
    let level = tool.effective_permission_level();
    let decision = classify(tool);
    // Redact the arguments before they cross to the renderer. Truncate so a
    // huge payload can't flood the prompt.
    let redacted = redact::redact_value(arguments);
    let mut summary = redacted.to_string();
    if summary.len() > 240 {
        summary.truncate(240);
        summary.push('…');
    }
    // `decision.required` is Prompt here (caller only builds a prompt when
    // consent is required). The renderer composes the expected-effect text
    // from `permission_level` + `tool_description` (D9/D10 item 2) — Rust
    // does not translate, so it sends the facts, not an English sentence.
    let _ = decision;
    ConsentPrompt {
        tool_call_id: tool_call_id.to_string(),
        connector_version_id: connector_version_id.to_string(),
        connector_name: connector_name.to_string(),
        tool_name: tool.name.clone(),
        arguments: redacted,
        permission_level: level,
        undeclared: tool.is_undeclared(),
        tool_description: tool.description.clone(),
        data_summary: summary,
        consent_copy: consent_copy.map(|s| s.to_string()),
        every_time: false,
    }
}

/// Classify a tool call and either return `Auto` or register a pending
/// consent (storing the oneshot sender in `pending`) and return the prompt +
/// receiver. The caller awaits the receiver; `resolve_consent` fulfills it.
///
/// When `remembered` is true and the live level is not Sensitive, Auto is
/// returned even for SideEffectful tools (approval memory, t1-2 M3).
///
/// `every_time` asks for every tool, also one that only reads, whatever is
/// remembered (`imported_chat`).
#[allow(clippy::too_many_arguments)]
pub async fn request_consent(
    active: &Arc<ActiveConnector>,
    pending: &PendingConsents,
    metas: &PendingConsentMetas,
    version: &conn_repo::ConnectorVersion,
    definition: &conn_repo::ConnectorDefinition,
    tool_call_id: &str,
    tool_name: &str,
    arguments: &serde_json::Value,
    conversation_id: Option<&str>,
    remembered: bool,
    every_time: bool,
) -> Result<ConsentRequirement, McpError> {
    let tool = classify_live(active, tool_name).await?;
    let decision = classify(&tool);
    let level = decision.level;
    // Sensitive is never auto-from-memory.
    let skip_prompt = !every_time && remembered && !matches!(level, PermissionLevel::Sensitive);
    match decision.required {
        ConsentKind::Auto if !every_time => Ok(ConsentRequirement::Auto { level }),
        ConsentKind::Prompt if skip_prompt => Ok(ConsentRequirement::Auto { level }),
        ConsentKind::Auto | ConsentKind::Prompt => {
            let mut prompt = build_prompt_with_def(
                &definition.name,
                definition.consent_copy.as_deref(),
                &version.id,
                tool_call_id,
                &tool,
                arguments,
            );
            prompt.every_time = every_time;
            let (tx, rx) = oneshot::channel();
            if let Ok(mut g) = pending.lock() {
                g.insert(tool_call_id.to_string(), tx);
            }
            if let Ok(mut g) = metas.lock() {
                g.insert(
                    tool_call_id.to_string(),
                    PendingConsentMeta {
                        connector_version_id: version.id.clone(),
                        tool_name: tool_name.to_string(),
                        conversation_id: conversation_id.map(|s| s.to_string()),
                        permission_level: level,
                        every_time,
                    },
                );
            }
            Ok(ConsentRequirement::Prompt {
                prompt: Box::new(prompt),
                decision: rx,
            })
        }
    }
}

/// Fulfill a pending consent decision (from the approve/deny IPC command).
/// Returns Ok if a pending consent was resolved, Err if none exists (already
/// resolved, or the tool call never required consent).
pub fn resolve_consent(
    pending: &PendingConsents,
    metas: &PendingConsentMetas,
    tool_call_id: &str,
    decision: ConsentDecision,
) -> Result<Option<PendingConsentMeta>, String> {
    let meta = metas
        .lock()
        .map_err(|_| "consent meta lock poisoned".to_string())?
        .remove(tool_call_id);
    let tx = pending
        .lock()
        .map_err(|_| "consent registry lock poisoned".to_string())?
        .remove(tool_call_id);
    match tx {
        Some(tx) => {
            tx.send(decision).map_err(|_| {
                "consent request was dropped before the decision arrived".to_string()
            })?;
            Ok(meta)
        }
        None => Err("no pending consent for this tool call".to_string()),
    }
}

/// Drop every pending consent as Denied (cancel / steer). Best-effort — a
/// dropped oneshot is the same outcome the waiter sees as cancellation.
pub fn deny_all_pending(pending: &PendingConsents, metas: &PendingConsentMetas) {
    if let Ok(mut g) = metas.lock() {
        g.clear();
    }
    let Ok(mut guard) = pending.lock() else {
        return;
    };
    let pending_ids: Vec<String> = guard.keys().cloned().collect();
    for id in pending_ids {
        if let Some(tx) = guard.remove(&id) {
            let _ = tx.send(ConsentDecision::Denied);
        }
    }
}

/// Drop the pending consents raised in `conversation_id` as Denied (a
/// helper's turn stopped or redirected), leaving every other turn's alone.
pub fn deny_pending_in(
    pending: &PendingConsents,
    metas: &PendingConsentMetas,
    conversation_id: &str,
) {
    let ids: Vec<String> = match metas.lock() {
        Ok(mut g) => {
            let ids: Vec<String> = g
                .iter()
                .filter(|(_, meta)| meta.conversation_id.as_deref() == Some(conversation_id))
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                g.remove(id);
            }
            ids
        }
        Err(_) => return,
    };
    let Ok(mut guard) = pending.lock() else {
        return;
    };
    for id in ids {
        if let Some(tx) = guard.remove(&id) {
            let _ = tx.send(ConsentDecision::Denied);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcp_runtime::protocol::McpTool;
    use serde_json::json;

    fn tool(name: &str, level: Option<PermissionLevel>) -> McpTool {
        McpTool {
            name: name.into(),
            description: "desc".into(),
            input_schema: json!({}),
            permission_level: level,
            annotations: None,
        }
    }

    #[test]
    fn read_only_is_auto() {
        let t = tool("echo", Some(PermissionLevel::ReadOnly));
        assert_eq!(classify(&t).required, ConsentKind::Auto);
    }

    #[test]
    fn an_undeclared_tool_asks_first() {
        let t = tool("mystery", None);
        assert_eq!(classify(&t).required, ConsentKind::Prompt);
        assert_eq!(classify(&t).level, PermissionLevel::SideEffectful);
        let prompt = build_prompt_with_def("Files", None, "v1", "tc1", &t, &json!({}));
        assert_eq!(prompt.permission_level, PermissionLevel::SideEffectful);
    }

    #[test]
    fn side_effectful_is_prompt() {
        let t = tool("post", Some(PermissionLevel::SideEffectful));
        assert_eq!(classify(&t).required, ConsentKind::Prompt);
    }

    #[test]
    fn prompt_redacts_arguments() {
        let t = tool("post", Some(PermissionLevel::SideEffectful));
        let args = json!({ "text": "token=Bearer sekrit", "channel": "general" });
        let prompt = build_prompt_with_def("Slack", Some("Be careful"), "v1", "tc1", &t, &args);
        assert_eq!(prompt.connector_name, "Slack");
        assert_eq!(prompt.consent_copy.as_deref(), Some("Be careful"));
        assert!(prompt.data_summary.contains("[redacted]"));
        assert!(!prompt.data_summary.contains("sekrit"));
        assert_eq!(prompt.permission_level, PermissionLevel::SideEffectful);
    }

    #[test]
    fn resolve_round_trips_a_decision() {
        let pending: PendingConsents = Arc::new(StdMutex::new(HashMap::new()));
        let metas: PendingConsentMetas = Arc::new(StdMutex::new(HashMap::new()));
        let (tx, mut rx) = oneshot::channel();
        pending.lock().unwrap().insert("tc".into(), tx);
        resolve_consent(&pending, &metas, "tc", ConsentDecision::Approved).unwrap();
        assert_eq!(rx.try_recv().unwrap(), ConsentDecision::Approved);
        // Second resolve fails (already resolved).
        assert!(resolve_consent(&pending, &metas, "tc", ConsentDecision::Denied).is_err());
    }

    #[test]
    fn denying_one_conversations_prompts_leaves_the_others() {
        let pending: PendingConsents = Arc::new(StdMutex::new(HashMap::new()));
        let metas: PendingConsentMetas = Arc::new(StdMutex::new(HashMap::new()));
        let mut receivers = Vec::new();
        for (id, conversation) in [("mine", "helper"), ("theirs", "sibling")] {
            let (tx, rx) = oneshot::channel();
            pending.lock().unwrap().insert(id.into(), tx);
            metas.lock().unwrap().insert(
                id.into(),
                PendingConsentMeta {
                    connector_version_id: "v1".into(),
                    tool_name: "post".into(),
                    conversation_id: Some(conversation.into()),
                    permission_level: PermissionLevel::SideEffectful,
                    every_time: false,
                },
            );
            receivers.push(rx);
        }
        deny_pending_in(&pending, &metas, "helper");
        assert_eq!(receivers[0].try_recv().unwrap(), ConsentDecision::Denied);
        assert!(receivers[1].try_recv().is_err(), "still waiting");
        assert!(pending.lock().unwrap().contains_key("theirs"));
        assert!(metas.lock().unwrap().contains_key("theirs"));
    }
}
