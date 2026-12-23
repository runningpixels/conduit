//! Chats that hold somebody else's app.
//!
//! **Change app** puts an imported app's page into a chat, where the model
//! reads its source. Text hidden in it can try to steer the model, and no
//! wording in the prompt reliably stops that. So the protection is here: in
//! such a chat nothing that reaches the user's files, the web, the clipboard,
//! memory or a connector runs on a standing approval. Each call asks, whatever
//! the chat's command level, saved rules, listed sites or remembered tools.
//!
//! What a chat holds is read from the database at each call, so a page that
//! arrives in the middle of a turn counts from the next call on.

use serde_json::Value;
use sqlx::SqlitePool;

use crate::agent_tools as tools;
use crate::browser::tools::OPEN_PAGE_TOOL;
use crate::db::repository::conversations;

/// Longest detail the card shows (a file's new text can be very long).
const MAX_DETAIL_CHARS: usize = 2_000;

/// Whether `conversation_id` holds an imported app's code. An unreadable
/// database counts as yes: the safe answer only adds a question.
pub async fn holds(pool: &SqlitePool, conversation_id: &str) -> bool {
    conversations::holds_imported(pool, conversation_id)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not tell whether a chat holds an imported app");
            true
        })
}

/// Whether `tool` waits for the user in such a chat. Commands, connector tools
/// and browser actions have cards of their own; reading the page that is open
/// needs none, since opening it asked.
pub fn asks_first(tool: &str) -> bool {
    matches!(
        tool,
        tools::WORKSPACE_READ_TOOL
            | tools::WORKSPACE_WRITE_TOOL
            | tools::WORKSPACE_EDIT_TOOL
            | tools::WORKSPACE_GLOB_TOOL
            | tools::WORKSPACE_GREP_TOOL
            | tools::WEB_FETCH_TOOL
            | OPEN_PAGE_TOOL
            | tools::CLIPBOARD_READ_TOOL
            | tools::CLIPBOARD_WRITE_TOOL
            | tools::REMEMBER_TOOL
            | crate::agents::kit::FORGET_TOOL
    )
}

/// What the card shows of a call: every argument in full (up to a limit), so
/// an address or a path can't hide what it carries.
pub fn detail(arguments: &Value) -> String {
    let text = match arguments {
        Value::Object(fields) => fields
            .iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| match v {
                Value::String(s) => format!("{k}: {s}"),
                other => format!("{k}: {other}"),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    };
    let total = text.chars().count();
    if total <= MAX_DETAIL_CHARS {
        return text;
    }
    let kept: String = text.chars().take(MAX_DETAIL_CHARS).collect();
    format!("{kept}\n… (+{})", total - MAX_DETAIL_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_reaches_out_asks_and_what_stays_in_the_chat_does_not() {
        for tool in [
            "workspace_read",
            "workspace_write",
            "workspace_grep",
            "web_fetch",
            "open_page",
            "clipboard_read",
            "remember",
            "forget",
        ] {
            assert!(asks_first(tool), "{tool}");
        }
        for tool in ["patch_document", "read_document", "calculator", "ask_user"] {
            assert!(!asks_first(tool), "{tool}");
        }
    }

    #[test]
    fn the_card_shows_the_whole_address_and_says_when_it_cut() {
        let url = "https://example.com/?q=what%20the%20user%20said";
        assert_eq!(detail(&json!({ "url": url })), format!("url: {url}"));
        let long = detail(&json!({ "content": "x".repeat(5_000) }));
        assert!(long.contains("… (+"), "{}", &long[long.len() - 30..]);
    }
}
