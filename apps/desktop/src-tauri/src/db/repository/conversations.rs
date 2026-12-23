//! `conversations` repository (M2).
//!
//! A conversation is a row with a stable local UUID id; messages, parts, and the
//! event log cascade-delete with it. `list` derives a `ConversationSummary`
//! (message count + last text preview) in one query so the history rail renders
//! without a second round-trip.

use std::path::Path;

use provider_core::schema::{Conversation, ConversationSummary, GenerationControls};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::{
    db::{
        repository::{artifacts, attachments, reply_versions},
        DbError,
    },
    encryption::Encryption,
    message_preview::summarize_message_content_for_preview,
    time::now_iso8601,
    validation,
};

/// One-level folder in the history rail. Empty folders stay as drop targets.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationFolder {
    pub id: String,
    pub name: String,
    pub created_at: String,
    /// The folder carries project settings (instructions, documents, skills or
    /// a working folder), so the rail can tell a project from a plain folder.
    #[serde(default)]
    pub has_settings: bool,
}

/// SQL for [`ConversationFolder::has_settings`] of the folder aliased `f`.
const FOLDER_HAS_SETTINGS_SQL: &str =
    "(EXISTS (SELECT 1 FROM project_settings ps WHERE ps.folder_id = f.id \
     AND (ps.user_instructions IS NOT NULL OR ps.workspace_root IS NOT NULL)) \
     OR EXISTS (SELECT 1 FROM project_skills k WHERE k.folder_id = f.id) \
     OR EXISTS (SELECT 1 FROM project_collections c WHERE c.folder_id = f.id))";

const FOLDER_NAME_MAX_CHARS: usize = 80;

/// Row shape for [`list`] (id, title, updated_at, message_count, last preview,
/// first user prompt, fork, pin, archive, folder id, folder name, scheduled).
type ConversationSummaryRow = (
    String,
    Option<String>,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);

/// Row shape for [`get`] (id, title, created_at, updated_at, cloud_id, metadata,
/// workspace_root, generation_controls JSON, user_instructions).
type ConversationRow = (
    String,
    Option<String>,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

const DISPLAY_TITLE_MAX_CHARS: usize = 60;

/// Create a conversation row with a fresh UUID id. Returns the full row.
pub async fn create(pool: &SqlitePool, title: Option<&str>) -> Result<Conversation, DbError> {
    let id = Uuid::new_v4().to_string();
    let now = now_iso8601();
    let title = title.map(|t| t.trim()).filter(|t| !t.is_empty());

    sqlx::query(
        "INSERT INTO conversations (id, title, created_at, updated_at) \
         VALUES (?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(title)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;

    Ok(Conversation {
        id,
        title: title.map(|s| s.to_string()),
        created_at: now.clone(),
        updated_at: now,
        cloud_id: None,
        metadata: None,
        workspace_root: None,
        generation_controls: None,
        user_instructions: None,
    })
}

/// List all chats newest-first, with message count and a preview of the last
/// text part for the history rail. A workflow's own conversation
/// (`kind = 'automation'`), a deck's chat (`kind = 'deck'`) and a draft's chat
/// (`kind = 'draft'`) are not chats and are left out.
pub async fn list(pool: &SqlitePool) -> Result<Vec<ConversationSummary>, DbError> {
    summaries(pool, "c.kind = 'chat'", None).await
}

/// One conversation's summary row, whatever its kind (`None` when it is gone).
pub async fn get_summary(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<ConversationSummary>, DbError> {
    Ok(summaries(pool, "c.id = ?", Some(id))
        .await?
        .into_iter()
        .next())
}

async fn summaries(
    pool: &SqlitePool,
    filter: &str,
    bind: Option<&str>,
) -> Result<Vec<ConversationSummary>, DbError> {
    let sql = format!(
        "SELECT c.id, c.title, c.updated_at, \
                (SELECT COUNT(*) FROM messages m WHERE m.conversation_id = c.id AND m.superseded_at IS NULL) AS message_count, \
                (SELECT mp.content FROM messages m2 \
                   JOIN message_parts mp ON mp.message_id = m2.id \
                   WHERE m2.conversation_id = c.id AND m2.superseded_at IS NULL AND mp.kind = 'text' AND mp.content IS NOT NULL \
                   ORDER BY m2.created_at DESC, mp.idx ASC LIMIT 1) AS last_message_preview, \
                (SELECT mp.content FROM messages um \
                   JOIN message_parts mp ON mp.message_id = um.id \
                   WHERE um.conversation_id = c.id AND um.role = 'user' AND um.superseded_at IS NULL \
                     AND mp.kind = 'text' AND mp.content IS NOT NULL AND TRIM(mp.content) != '' \
                   ORDER BY um.created_at ASC, mp.idx ASC LIMIT 1) AS first_user_prompt, \
                c.forked_from_conversation_id, \
                c.pinned_at, \
                c.archived_at, \
                c.folder_id, \
                f.name AS folder_name, \
                COALESCE(json_valid(c.metadata) AND json_extract(c.metadata, '$.scheduled') IS NOT NULL, 0) AS scheduled \
         FROM conversations c \
         LEFT JOIN conversation_folders f ON f.id = c.folder_id \
         WHERE {filter} \
         ORDER BY c.updated_at DESC"
    );
    let mut query = sqlx::query_as::<_, ConversationSummaryRow>(&sql);
    if let Some(value) = bind {
        query = query.bind(value);
    }
    let rows = query.fetch_all(pool).await?;

    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                title,
                updated_at,
                message_count,
                last_message_preview,
                first_user_prompt,
                forked_from,
                pinned_at,
                archived_at,
                folder_id,
                folder_name,
                scheduled,
            )| {
                ConversationSummary {
                    id,
                    display_title: resolve_display_title(
                        title.as_deref(),
                        first_user_prompt.as_deref(),
                    ),
                    title,
                    updated_at,
                    message_count: message_count.max(0) as u32,
                    last_message_preview: last_message_preview
                        .as_deref()
                        .and_then(summarize_message_content_for_preview),
                    forked_from_conversation_id: forked_from,
                    pinned_at,
                    archived_at,
                    folder_id,
                    folder_name,
                    scheduled: (scheduled != 0).then_some(true),
                }
            },
        )
        .collect())
}

fn parse_generation_controls(raw: Option<String>) -> Option<GenerationControls> {
    raw.filter(|s| !s.trim().is_empty())
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn serialize_generation_controls(controls: Option<&GenerationControls>) -> Option<String> {
    controls.and_then(|c| {
        if validation::generation_controls_is_empty(c) {
            None
        } else {
            serde_json::to_string(c).ok()
        }
    })
}

fn map_conversation_row(
    (
        id,
        title,
        created_at,
        updated_at,
        cloud_id,
        metadata,
        workspace_root,
        generation_controls,
        user_instructions,
    ): ConversationRow,
) -> Conversation {
    Conversation {
        id,
        title,
        created_at,
        updated_at,
        cloud_id,
        metadata: metadata.and_then(|s| serde_json::from_str(&s).ok()),
        workspace_root,
        generation_controls: parse_generation_controls(generation_controls),
        user_instructions,
    }
}

/// Fetch one conversation, or `None` if it does not exist.
///
/// `user_instructions` is returned in stored form (ciphertext when encryption
/// is On). IPC callers must run [`reveal_user_instructions`] before sending
/// the row to the renderer.
pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Conversation>, DbError> {
    let row: Option<ConversationRow> = sqlx::query_as(
        "SELECT id, title, created_at, updated_at, cloud_id, metadata, workspace_root, \
             generation_controls, user_instructions \
             FROM conversations WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(map_conversation_row))
}

/// Decrypt `user_instructions` for IPC. Identity when encryption is Off.
pub fn reveal_user_instructions(
    enc: &Encryption,
    mut conv: Conversation,
) -> Result<Conversation, DbError> {
    if let Some(raw) = conv.user_instructions.take() {
        let plain = enc.decrypt(&raw)?;
        conv.user_instructions = if plain.trim().is_empty() {
            None
        } else {
            Some(plain)
        };
    }
    Ok(conv)
}

/// Delete a conversation; `messages`, `message_parts`, and `provider_event_log`
/// rows cascade-delete via FK `ON DELETE CASCADE`.
pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM conversations WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Delete a conversation and remove associated artifact/attachment files from disk.
pub async fn delete_with_files(
    pool: &SqlitePool,
    artifacts_dir: &Path,
    attachments_dir: &Path,
    id: &str,
) -> Result<(), DbError> {
    let artifact_refs = artifacts::list_file_refs_for_conversation(pool, id).await?;
    let attachment_refs = attachments::list_blob_refs_for_conversation(pool, id).await?;

    delete(pool, id).await?;

    artifacts::remove_artifact_files(artifacts_dir, &artifact_refs);
    attachments::remove_blobs_if_unreferenced(pool, attachments_dir, &attachment_refs).await?;

    Ok(())
}

/// Delete every conversation and remove associated artifact/attachment files.
pub async fn delete_all_with_files(
    pool: &SqlitePool,
    artifacts_dir: &Path,
    attachments_dir: &Path,
) -> Result<(), DbError> {
    let artifact_refs = artifacts::list_all_file_refs(pool).await?;
    let attachment_refs = attachments::list_all_blob_refs(pool).await?;

    sqlx::query("DELETE FROM conversations")
        .execute(pool)
        .await?;

    artifacts::remove_artifact_files(artifacts_dir, &artifact_refs);
    attachments::remove_blobs_if_unreferenced(pool, attachments_dir, &attachment_refs).await?;

    Ok(())
}

/// Set or clear the workspace folder bound to this conversation.
pub async fn set_workspace_root(
    pool: &SqlitePool,
    id: &str,
    workspace_root: Option<&str>,
) -> Result<(), DbError> {
    let root = workspace_root
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    sqlx::query("UPDATE conversations SET workspace_root = ?, updated_at = ? WHERE id = ?")
        .bind(root)
        .bind(now_iso8601())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Key in `conversations.metadata` set when the user turned folder access off
/// for this chat (the folder chip's ×). The Settings default folder then does
/// not apply to it; picking a folder again clears the key.
pub const WORKSPACE_DISABLED_KEY: &str = "workspaceDisabled";

/// True when folder access is turned off for this conversation.
pub fn workspace_disabled(conversation: &Conversation) -> bool {
    conversation
        .metadata
        .as_ref()
        .and_then(|m| m.get(WORKSPACE_DISABLED_KEY))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Turn folder access off (or back on) for one conversation, keeping the rest
/// of its metadata.
pub async fn set_workspace_disabled(
    pool: &SqlitePool,
    id: &str,
    disabled: bool,
) -> Result<(), DbError> {
    let sql = if disabled {
        "UPDATE conversations SET metadata = json_set(COALESCE(metadata, '{}'), '$.workspaceDisabled', json('true')), \
         updated_at = ? WHERE id = ?"
    } else {
        "UPDATE conversations SET metadata = CASE WHEN metadata IS NULL THEN NULL \
         ELSE json_remove(metadata, '$.workspaceDisabled') END, \
         updated_at = ? WHERE id = ?"
    };
    sqlx::query(sql)
        .bind(now_iso8601())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Key in `conversations.metadata` holding the chat's command level.
pub const COMMANDS_KEY: &str = "commands";

/// The chat's command level (`chat_shell`); Off when never set.
pub fn chat_commands(conversation: &Conversation) -> provider_core::schema::CommandLevel {
    conversation
        .metadata
        .as_ref()
        .and_then(|m| m.get(COMMANDS_KEY))
        .and_then(|v| v.get("level"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

/// Set the chat's command level, keeping the rest of its metadata.
pub async fn set_chat_commands(
    pool: &SqlitePool,
    id: &str,
    level: provider_core::schema::CommandLevel,
) -> Result<(), DbError> {
    let level = serde_json::to_string(&level).map_err(|e| DbError::Query(e.to_string()))?;
    sqlx::query(
        "UPDATE conversations SET metadata = json_set(COALESCE(metadata, '{}'), \
         '$.commands', json_object('level', json(?))), updated_at = ? WHERE id = ?",
    )
    .bind(level)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Key in `conversations.metadata` holding the chat's browser switches.
pub const BROWSER_KEY: &str = "browser";

/// A chat's browser: whether its turns get the browser tools (`use`), whether
/// they may click and type (`act`, only with `use`), the sites where
/// actions go ahead without asking (`sites`, `*` for every site), and its
/// own pace (`pace`; absent follows Settings).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatBrowser {
    #[serde(rename = "use")]
    pub use_browser: bool,
    pub act: bool,
    pub sites: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<crate::browser::pace::Pace>,
}

/// The chat's browser switches; all off and no sites when never set.
pub fn chat_browser(conversation: &Conversation) -> ChatBrowser {
    let Some(value) = conversation
        .metadata
        .as_ref()
        .and_then(|m| m.get(BROWSER_KEY))
    else {
        return ChatBrowser::default();
    };
    let mut browser: ChatBrowser = serde_json::from_value(value.clone()).unwrap_or_default();
    browser.act &= browser.use_browser;
    browser
}

/// Set the chat's two browser switches, keeping its site list and the rest
/// of its metadata. `act` is stored off when `use_browser` is off.
pub async fn set_chat_browser(
    pool: &SqlitePool,
    id: &str,
    use_browser: bool,
    act: bool,
) -> Result<(), DbError> {
    let act = act && use_browser;
    sqlx::query(
        "UPDATE conversations SET metadata = json_set(COALESCE(metadata, '{}'), \
         '$.browser', json_set(COALESCE(json_extract(COALESCE(metadata, '{}'), '$.browser'), '{}'), \
         '$.use', json(?), '$.act', json(?))), updated_at = ? WHERE id = ?",
    )
    .bind(if use_browser { "true" } else { "false" })
    .bind(if act { "true" } else { "false" })
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Replace the chat's browser site list (already normalized), keeping its
/// switches and the rest of its metadata.
pub async fn set_chat_browser_sites(
    pool: &SqlitePool,
    id: &str,
    sites: &[String],
) -> Result<(), DbError> {
    let sites = serde_json::to_string(sites).unwrap_or_else(|_| "[]".to_string());
    sqlx::query(
        "UPDATE conversations SET metadata = json_set(COALESCE(metadata, '{}'), \
         '$.browser', json_set(COALESCE(json_extract(COALESCE(metadata, '{}'), '$.browser'), '{}'), \
         '$.sites', json(?))), updated_at = ? WHERE id = ?",
    )
    .bind(sites)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Set the chat's own browser pace (`None` follows Settings), keeping its
/// switches, sites and the rest of its metadata.
pub async fn set_chat_browser_pace(
    pool: &SqlitePool,
    id: &str,
    pace: Option<crate::browser::pace::Pace>,
) -> Result<(), DbError> {
    let pace = serde_json::to_string(&pace).unwrap_or_else(|_| "null".to_string());
    sqlx::query(
        "UPDATE conversations SET metadata = json_set(COALESCE(metadata, '{}'), \
         '$.browser', json_set(COALESCE(json_extract(COALESCE(metadata, '{}'), '$.browser'), '{}'), \
         '$.pace', json(?))), updated_at = ? WHERE id = ?",
    )
    .bind(pace)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Add one site to the chat's browser site list, unless it is there already.
pub async fn add_chat_browser_site(pool: &SqlitePool, id: &str, site: &str) -> Result<(), DbError> {
    let Some(conversation) = get(pool, id).await? else {
        return Ok(());
    };
    let mut sites = chat_browser(&conversation).sites;
    if sites.iter().any(|s| s == site) {
        return Ok(());
    }
    sites.push(site.to_string());
    set_chat_browser_sites(pool, id, &sites).await
}

/// The `metadata` a fork starts with: the folder-access switch carries over,
/// like the workspace root itself, and the browser switches and pace (not
/// the site list, which the user grants per chat).
fn fork_metadata(source: &Conversation) -> Option<String> {
    let mut metadata = serde_json::Map::new();
    if workspace_disabled(source) {
        metadata.insert(WORKSPACE_DISABLED_KEY.to_string(), serde_json::json!(true));
    }
    let browser = chat_browser(source);
    if browser.use_browser {
        let mut carried = serde_json::json!({ "use": true, "act": browser.act });
        if let Some(pace) = browser.pace {
            carried["pace"] = serde_json::json!(pace);
        }
        metadata.insert(BROWSER_KEY.to_string(), carried);
    }
    (!metadata.is_empty()).then(|| serde_json::Value::Object(metadata).to_string())
}

/// Set or clear per-conversation generation controls and user instructions.
/// `None` on either argument clears that override (inherit app defaults).
/// User instructions are encrypted when `enc` is On.
pub async fn set_chat_settings(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
    generation_controls: Option<&GenerationControls>,
    user_instructions: Option<&str>,
) -> Result<(), DbError> {
    let controls_json = serialize_generation_controls(generation_controls);
    let instructions = match user_instructions {
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(enc.encrypt(trimmed)?)
            }
        }
        None => None,
    };
    sqlx::query(
        "UPDATE conversations SET generation_controls = ?, user_instructions = ?, updated_at = ? \
         WHERE id = ?",
    )
    .bind(controls_json)
    .bind(instructions)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Bump `updated_at` to now — called when a message is added to the conversation.
pub async fn touch(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE conversations SET updated_at = ? WHERE id = ?")
        .bind(now_iso8601())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Bump `updated_at` to an explicit timestamp. Used by the M3 backfill job,
/// which imports legacy turns with their original `created_at` so the history
/// rail orders them as they originally occurred (not all "now").
pub async fn touch_at(pool: &SqlitePool, id: &str, updated_at: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE conversations SET updated_at = ? WHERE id = ?")
        .bind(updated_at)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Set (or clear) the explicit conversation title used by the history rail.
pub async fn set_title(pool: &SqlitePool, id: &str, title: &str) -> Result<(), DbError> {
    let trimmed = title.trim();
    let value = if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    };
    sqlx::query("UPDATE conversations SET title = ?, updated_at = ? WHERE id = ?")
        .bind(value)
        .bind(now_iso8601())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

fn normalize_folder_name(name: &str) -> Result<String, DbError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(DbError::Query("folder name must not be empty".into()));
    }
    if trimmed.chars().count() > FOLDER_NAME_MAX_CHARS {
        return Err(DbError::Query(format!(
            "folder name must be at most {FOLDER_NAME_MAX_CHARS} characters"
        )));
    }
    Ok(trimmed.to_string())
}

/// Pin or unpin a conversation. Does not bump `updated_at`. Pinning an archived
/// chat restores it so it can sit at the top of the rail.
pub async fn set_pinned(pool: &SqlitePool, id: &str, pinned: bool) -> Result<(), DbError> {
    if pinned {
        sqlx::query(
            "UPDATE conversations SET pinned_at = COALESCE(pinned_at, ?), archived_at = NULL \
             WHERE id = ?",
        )
        .bind(now_iso8601())
        .bind(id)
        .execute(pool)
        .await?;
    } else {
        sqlx::query("UPDATE conversations SET pinned_at = NULL WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Archive or restore a conversation. Does not bump `updated_at` or clear pin.
pub async fn set_archived(pool: &SqlitePool, id: &str, archived: bool) -> Result<(), DbError> {
    if archived {
        sqlx::query("UPDATE conversations SET archived_at = COALESCE(archived_at, ?) WHERE id = ?")
            .bind(now_iso8601())
            .bind(id)
            .execute(pool)
            .await?;
    } else {
        sqlx::query("UPDATE conversations SET archived_at = NULL WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Move a conversation into a folder, or clear `folder_id`. Does not bump
/// `updated_at`. A missing folder id is an error. Filing an archived chat
/// restores it so it can appear under the folder.
pub async fn set_folder(
    pool: &SqlitePool,
    conversation_id: &str,
    folder_id: Option<&str>,
) -> Result<(), DbError> {
    if let Some(fid) = folder_id {
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT id FROM conversation_folders WHERE id = ?")
                .bind(fid)
                .fetch_optional(pool)
                .await?;
        if exists.is_none() {
            return Err(DbError::Query("folder not found".into()));
        }
        sqlx::query("UPDATE conversations SET folder_id = ?, archived_at = NULL WHERE id = ?")
            .bind(fid)
            .bind(conversation_id)
            .execute(pool)
            .await?;
    } else {
        sqlx::query("UPDATE conversations SET folder_id = NULL WHERE id = ?")
            .bind(conversation_id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Create a one-level folder. Names are unique ignoring case.
pub async fn create_folder(pool: &SqlitePool, name: &str) -> Result<ConversationFolder, DbError> {
    let name = normalize_folder_name(name)?;
    let id = Uuid::new_v4().to_string();
    let now = now_iso8601();
    let result =
        sqlx::query("INSERT INTO conversation_folders (id, name, created_at) VALUES (?, ?, ?)")
            .bind(&id)
            .bind(&name)
            .bind(&now)
            .execute(pool)
            .await;
    match result {
        Ok(_) => Ok(ConversationFolder {
            id,
            name,
            created_at: now,
            has_settings: false,
        }),
        Err(sqlx::Error::Database(err)) if err.is_unique_violation() => Err(DbError::Query(
            format!("a folder named \"{name}\" already exists"),
        )),
        Err(e) => Err(e.into()),
    }
}

/// Rename a folder. Unique-name rule still holds.
pub async fn rename_folder(
    pool: &SqlitePool,
    id: &str,
    name: &str,
) -> Result<ConversationFolder, DbError> {
    let name = normalize_folder_name(name)?;
    let result = sqlx::query("UPDATE conversation_folders SET name = ? WHERE id = ?")
        .bind(&name)
        .bind(id)
        .execute(pool)
        .await;
    match result {
        Err(sqlx::Error::Database(err)) if err.is_unique_violation() => {
            return Err(DbError::Query(format!(
                "a folder named \"{name}\" already exists"
            )));
        }
        Err(e) => return Err(e.into()),
        Ok(res) => {
            if res.rows_affected() == 0 {
                return Err(DbError::Query("folder not found".into()));
            }
        }
    }
    let (created_at, has_settings): (String, bool) = sqlx::query_as(&format!(
        "SELECT f.created_at, {FOLDER_HAS_SETTINGS_SQL} FROM conversation_folders f WHERE f.id = ?"
    ))
    .bind(id)
    .fetch_one(pool)
    .await?;
    Ok(ConversationFolder {
        id: id.to_string(),
        name,
        created_at,
        has_settings,
    })
}

/// Delete a folder and unfile its conversations (`folder_id` → NULL).
pub async fn delete_folder(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE conversations SET folder_id = NULL WHERE folder_id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM conversation_folders WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// List folders alphabetically by name.
pub async fn list_folders(pool: &SqlitePool) -> Result<Vec<ConversationFolder>, DbError> {
    let rows: Vec<(String, String, String, bool)> = sqlx::query_as(&format!(
        "SELECT f.id, f.name, f.created_at, {FOLDER_HAS_SETTINGS_SQL} \
         FROM conversation_folders f ORDER BY f.name COLLATE NOCASE"
    ))
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, created_at, has_settings)| ConversationFolder {
            id,
            name,
            created_at,
            has_settings,
        })
        .collect())
}

/// Ensure a conversation row exists for `id`, creating a title-less row if it
/// does not. Idempotent. The stream path calls this before writing events so a
/// request referencing a not-yet-persisted conversation id (e.g. a legacy or
/// frontend-generated id) does not violate the `messages.conversation_id` FK.
pub async fn ensure_exists(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let now = now_iso8601();
    sqlx::query(
        "INSERT OR IGNORE INTO conversations (id, title, created_at, updated_at) \
         VALUES (?, NULL, ?, ?)",
    )
    .bind(id)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

/// SQL true for a row of `conversations` that is an empty chat: a listed chat
/// (`kind = 'chat'`) the user never put anything in. No message (superseded
/// ones count too), no name, pin, archive or fork origin, no instructions of
/// its own, not written by a scheduled task, and nothing else that hangs off
/// it: no artifact, attachment, research run, draft, deck, workflow, agent
/// call, skill, document collection, excluded document or usage row. Toggles
/// in `metadata` (browser, commands, folder access) and the project it was
/// started in do not count: they are a click away in the next new chat.
///
/// Anything it misses errs towards keeping the chat. Deleting one this does
/// select loses nothing the user typed or made.
const EMPTY_CHAT_SQL: &str = "conversations.kind = 'chat' \
     AND (conversations.title IS NULL OR TRIM(conversations.title) = '') \
     AND conversations.pinned_at IS NULL \
     AND conversations.archived_at IS NULL \
     AND conversations.forked_from_conversation_id IS NULL \
     AND conversations.user_instructions IS NULL \
     AND NOT COALESCE(json_valid(conversations.metadata) \
         AND json_extract(conversations.metadata, '$.scheduled') IS NOT NULL, 0) \
     AND NOT EXISTS (SELECT 1 FROM messages x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM artifacts x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM attachments x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM research_runs x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM drafts x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM decks x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM workflows x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM agent_calls x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM conversation_skills x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM conversation_collections x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM conversation_excluded_documents x WHERE x.conversation_id = conversations.id) \
     AND NOT EXISTS (SELECT 1 FROM usage_summary x WHERE x.conversation_id = conversations.id)";

/// Delete `id` if it is an empty chat ([`EMPTY_CHAT_SQL`]), in one statement so
/// nothing can land in it between the check and the delete. Returns whether
/// it was deleted. An empty chat owns no files, so none are removed.
pub async fn delete_if_empty_chat(pool: &SqlitePool, id: &str) -> Result<bool, DbError> {
    let sql = format!("DELETE FROM conversations WHERE id = ? AND {EMPTY_CHAT_SQL}");
    let done = sqlx::query(&sql).bind(id).execute(pool).await?;
    Ok(done.rows_affected() > 0)
}

/// Delete every empty chat ([`EMPTY_CHAT_SQL`]) except `keep`, returning the
/// ids deleted. The startup sweep: a chat opened and left without a word
/// should not wait in the history rail for the user to delete it.
pub async fn delete_empty_chats(
    pool: &SqlitePool,
    keep: Option<&str>,
) -> Result<Vec<String>, DbError> {
    let sql =
        format!("DELETE FROM conversations WHERE id IS NOT ? AND {EMPTY_CHAT_SQL} RETURNING id");
    let rows: Vec<(String,)> = sqlx::query_as(&sql).bind(keep).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

/// Mark what a conversation is: `'chat'` (the default, listed in the history
/// rail), `'automation'` (a workflow's own conversation, not listed) or
/// `'deck'` (the chat bound to a Slides deck, shown only in Slides) or `'draft'`
/// (the chat a Writing draft is written in, shown only in Writing).
pub async fn set_kind(pool: &SqlitePool, id: &str, kind: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE conversations SET kind = ? WHERE id = ?")
        .bind(kind)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Mark a chat as the result of a scheduled run: `{ "scheduled": { "workflowId",
/// "runId" } }` in its metadata, beside whatever else is there, so the app can
/// show where it came from and link back to the task.
pub async fn set_scheduled(
    pool: &SqlitePool,
    id: &str,
    workflow_id: &str,
    run_id: &str,
) -> Result<(), DbError> {
    let scheduled = serde_json::json!({ "workflowId": workflow_id, "runId": run_id });
    sqlx::query(
        "UPDATE conversations SET metadata = json_set(COALESCE(metadata, '{}'), '$.scheduled', json(?)) \
         WHERE id = ?",
    )
    .bind(scheduled.to_string())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Resolve the history-rail label: explicit title, else first user prompt.
///
/// `None` when the chat has neither. The caller decides what to show for that,
/// because the answer is a translated sentence and this layer has no locale.
pub fn resolve_display_title(
    title: Option<&str>,
    first_user_prompt: Option<&str>,
) -> Option<String> {
    if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
        return Some(truncate_chars(t, DISPLAY_TITLE_MAX_CHARS));
    }
    if let Some(prompt) = first_user_prompt {
        let normalized = normalize_whitespace(prompt);
        if !normalized.is_empty() {
            return Some(truncate_chars(&normalized, DISPLAY_TITLE_MAX_CHARS));
        }
    }
    None
}

fn normalize_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let truncated: String = s.chars().take(max).collect();
    format!("{truncated}…")
}

// ---------------------------------------------------------------------------
// Retry & Fork support (Competitive Feature)
// ---------------------------------------------------------------------------

/// Get the request_id of the most recent assistant turn, if any.
/// In the real stream pipeline, the request_id is set by the event-log fold.
/// For messages inserted via `insert_message_in_txn`, request_id may be NULL.
pub async fn last_assistant_request_id(
    pool: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<String>, DbError> {
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT COALESCE(request_id, id) FROM messages \
         WHERE conversation_id = ? AND role = 'assistant' AND superseded_at IS NULL \
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(conversation_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(r,)| r))
}

/// Remove the last assistant turn (messages, parts, event log, tool calls)
/// in a transaction. Returns the turn identifier (request_id or message id)
/// of the removed turn, or None if the conversation has no assistant turns.
pub async fn remove_last_assistant_turn(
    pool: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<String>, DbError> {
    let turn_id = last_assistant_request_id(pool, conversation_id).await?;
    if let Some(ref tid) = turn_id {
        let mut tx = pool.begin().await?;
        // The reply's earlier versions go with it: those of the user message
        // it answers.
        let last_user: Option<(String,)> = sqlx::query_as(
            "SELECT id FROM messages \
             WHERE conversation_id = ? AND role = 'user' AND superseded_at IS NULL \
               AND created_at < (SELECT MIN(created_at) FROM messages \
                                 WHERE conversation_id = ? AND (request_id = ? OR id = ?)) \
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(conversation_id)
        .bind(conversation_id)
        .bind(tid)
        .bind(tid)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((user_id,)) = last_user {
            let hidden =
                reply_versions::superseded_for(&mut tx, conversation_id, &[user_id]).await?;
            delete_rows_in_txn(&mut tx, conversation_id, &hidden).await?;
        }
        // Delete tool calls for this request_id (match by request_id or id)
        sqlx::query("DELETE FROM tool_calls WHERE request_id = ?")
            .bind(tid)
            .execute(&mut *tx)
            .await?;
        // Delete event log rows for this turn
        sqlx::query("DELETE FROM provider_event_log WHERE conversation_id = ? AND request_id = ?")
            .bind(conversation_id)
            .bind(tid)
            .execute(&mut *tx)
            .await?;
        // Delete message (message_parts cascade via FK). Match by request_id
        // or message id (for manually-inserted messages without request_id).
        sqlx::query(
            "DELETE FROM messages WHERE conversation_id = ? AND (request_id = ? OR id = ?)",
        )
        .bind(conversation_id)
        .bind(tid)
        .bind(tid)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    Ok(turn_id)
}

/// Metadata mark of a chat that holds an imported app's code without holding
/// its page: a branch of such a chat, or an agent working for one.
const IMPORTED_KEY: &str = "$.holdsImported";

/// Whether a chat holds an imported app's code: one of its pages does, or it
/// was marked ([`mark_holds_imported`]).
pub async fn holds_imported(pool: &SqlitePool, id: &str) -> Result<bool, DbError> {
    let held: i64 = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM artifacts WHERE conversation_id = ?1 AND imported = 1) \
             OR EXISTS(SELECT 1 FROM artifacts a JOIN apps ON apps.source_artifact_id = a.id \
                       WHERE a.conversation_id = ?1 AND apps.origin = 'imported') \
             OR EXISTS(SELECT 1 FROM conversations \
                       WHERE id = ?1 AND json_extract(metadata, ?2) = 1)",
    )
    .bind(id)
    .bind(IMPORTED_KEY)
    .fetch_one(pool)
    .await?;
    Ok(held != 0)
}

/// Mark a chat as holding an imported app's code. Never taken off again.
pub async fn mark_holds_imported(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE conversations \
         SET metadata = json_set(COALESCE(metadata, '{}'), ?, json('true')) WHERE id = ?",
    )
    .bind(IMPORTED_KEY)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Create a fork of a conversation up to a specific message.
/// Copies the source conversation's messages up to and including
/// `fork_point_message_id` into a new conversation with branch metadata.
pub async fn fork_at(
    pool: &SqlitePool,
    source_conversation_id: &str,
    fork_point_message_id: &str,
    fork_label: Option<&str>,
) -> Result<Conversation, DbError> {
    use crate::db::repository::messages;

    // Load the source messages + parts into memory FIRST (before opening the
    // transaction) to avoid holding the pool's only connection while reading.
    let source_msgs = messages::load_conversation_messages(pool, source_conversation_id).await?;
    // Keep messages up to and including the fork point
    let cutoff = source_msgs
        .iter()
        .find(|m| m.id == fork_point_message_id)
        .map(|m| m.created_at.clone())
        .ok_or_else(|| DbError::Query("fork point message not found".into()))?;
    let to_copy: Vec<&provider_core::schema::Message> = source_msgs
        .iter()
        .filter(|m| m.created_at <= cutoff)
        .collect();

    insert_fork(
        pool,
        source_conversation_id,
        fork_point_message_id,
        fork_label,
        &to_copy,
    )
    .await
}

/// Delete `message_id` and every later message in the conversation (parts cascade),
/// plus matching `tool_calls` and `provider_event_log` rows. Used by edit-and-resend
/// when truncating the tip in place.
pub async fn truncate_from(
    pool: &SqlitePool,
    conversation_id: &str,
    message_id: &str,
) -> Result<(), DbError> {
    use crate::db::repository::messages;

    let msgs = messages::load_conversation_messages(pool, conversation_id).await?;
    let idx = msgs
        .iter()
        .position(|m| m.id == message_id)
        .ok_or_else(|| DbError::Query("message not found".into()))?;
    let to_remove = &msgs[idx..];

    let mut turn_keys: Vec<String> = Vec::new();
    for msg in to_remove {
        let key = msg.request_id.clone().unwrap_or_else(|| msg.id.clone());
        if !turn_keys.iter().any(|k| k == &key) {
            turn_keys.push(key);
        }
    }

    let mut tx = pool.begin().await?;
    // Earlier versions of the removed replies go with them.
    let removed_ids: Vec<String> = to_remove.iter().map(|m| m.id.clone()).collect();
    let hidden = reply_versions::superseded_for(&mut tx, conversation_id, &removed_ids).await?;
    delete_rows_in_txn(&mut tx, conversation_id, &hidden).await?;
    for key in &turn_keys {
        sqlx::query("DELETE FROM tool_calls WHERE request_id = ?")
            .bind(key)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM provider_event_log WHERE conversation_id = ? AND request_id = ?")
            .bind(conversation_id)
            .bind(key)
            .execute(&mut *tx)
            .await?;
    }
    for msg in to_remove {
        sqlx::query("DELETE FROM messages WHERE conversation_id = ? AND id = ?")
            .bind(conversation_id)
            .bind(&msg.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    touch(pool, conversation_id).await?;
    Ok(())
}

/// Delete message rows given as `(message id, turn key)` with the tool calls
/// and event log of their turns.
async fn delete_rows_in_txn(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    conversation_id: &str,
    rows: &[(String, String)],
) -> Result<(), DbError> {
    for (id, key) in rows {
        sqlx::query("DELETE FROM tool_calls WHERE request_id = ?")
            .bind(key)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM provider_event_log WHERE conversation_id = ? AND request_id = ?")
            .bind(conversation_id)
            .bind(key)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM messages WHERE conversation_id = ? AND id = ?")
            .bind(conversation_id)
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Fork a conversation copying only messages *before* `before_message_id`
/// (exclusive). Empty prefix is allowed (edit of the first user turn mid-thread).
/// `fork_point_message_id` is set to `before_message_id` on the source.
pub async fn fork_before(
    pool: &SqlitePool,
    source_conversation_id: &str,
    before_message_id: &str,
    fork_label: Option<&str>,
) -> Result<Conversation, DbError> {
    use crate::db::repository::messages;

    let source_msgs = messages::load_conversation_messages(pool, source_conversation_id).await?;
    let idx = source_msgs
        .iter()
        .position(|m| m.id == before_message_id)
        .ok_or_else(|| DbError::Query("fork point message not found".into()))?;
    let to_copy: Vec<&provider_core::schema::Message> = source_msgs[..idx].iter().collect();

    insert_fork(
        pool,
        source_conversation_id,
        before_message_id,
        fork_label,
        &to_copy,
    )
    .await
}

/// Create a fork of `source_conversation_id` holding copies of `to_copy`
/// (new ids), with the source's workspace, controls, instructions, folder,
/// skills and collections. `fork_point_message_id` is recorded as where it
/// branched off.
pub(crate) async fn insert_fork(
    pool: &SqlitePool,
    source_conversation_id: &str,
    fork_point_message_id: &str,
    fork_label: Option<&str>,
    to_copy: &[&provider_core::schema::Message],
) -> Result<Conversation, DbError> {
    use crate::db::repository::messages;
    let source = get(pool, source_conversation_id)
        .await?
        .ok_or_else(|| DbError::Query("source conversation not found".into()))?;
    let source_folder_id: Option<String> =
        sqlx::query_scalar("SELECT folder_id FROM conversations WHERE id = ?")
            .bind(source_conversation_id)
            .fetch_one(pool)
            .await?;
    // The pages stay behind, but what the model read of them is copied.
    let imported = holds_imported(pool, source_conversation_id).await?;

    let mut tx = pool.begin().await?;

    let fork_id = Uuid::new_v4().to_string();
    let now = now_iso8601();
    let label = fork_label.unwrap_or("Fork");

    sqlx::query(
        "INSERT INTO conversations \
         (id, title, forked_from_conversation_id, fork_point_message_id, \
          workspace_root, generation_controls, user_instructions, folder_id, \
          metadata, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&fork_id)
    .bind(label)
    .bind(source_conversation_id)
    .bind(fork_point_message_id)
    .bind(&source.workspace_root)
    .bind(serialize_generation_controls(
        source.generation_controls.as_ref(),
    ))
    .bind(&source.user_instructions)
    .bind(&source_folder_id)
    .bind(fork_metadata(&source))
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    if imported {
        sqlx::query(
            "UPDATE conversations \
             SET metadata = json_set(COALESCE(metadata, '{}'), ?, json('true')) WHERE id = ?",
        )
        .bind(IMPORTED_KEY)
        .bind(&fork_id)
        .execute(&mut *tx)
        .await?;
    }

    messages::insert_copied_messages_in_txn(&mut tx, &fork_id, to_copy).await?;

    sqlx::query(
        "INSERT INTO conversation_skills (conversation_id, skill_id) \
         SELECT ?, skill_id FROM conversation_skills WHERE conversation_id = ?",
    )
    .bind(&fork_id)
    .bind(source_conversation_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO conversation_collections (conversation_id, collection_id) \
         SELECT ?, collection_id FROM conversation_collections WHERE conversation_id = ?",
    )
    .bind(&fork_id)
    .bind(source_conversation_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Conversation {
        id: fork_id,
        title: Some(label.to_string()),
        created_at: now.clone(),
        updated_at: now,
        cloud_id: None,
        metadata: fork_metadata(&source).and_then(|s| serde_json::from_str(&s).ok()),
        workspace_root: source.workspace_root,
        generation_controls: source.generation_controls,
        user_instructions: source.user_instructions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_display_title_prefers_explicit_title() {
        assert_eq!(
            resolve_display_title(Some("My chat"), Some("first prompt")),
            Some("My chat".to_string())
        );
    }

    #[test]
    fn resolve_display_title_uses_first_user_prompt_when_untitled() {
        assert_eq!(
            resolve_display_title(None, Some("How do I refactor this module?")),
            Some("How do I refactor this module?".to_string())
        );
    }

    #[test]
    fn resolve_display_title_normalizes_and_truncates_prompt() {
        let long = "word ".repeat(30);
        let resolved = resolve_display_title(None, Some(&long)).expect("a prompt resolves");
        assert!(resolved.ends_with('…'));
        assert!(resolved.chars().count() <= DISPLAY_TITLE_MAX_CHARS + 1);
    }

    #[test]
    fn resolve_display_title_falls_back_when_empty() {
        // `None`, not a label: naming the empty case is the renderer's job,
        // because the name is a translated sentence.
        assert_eq!(resolve_display_title(None, None), None);
        assert_eq!(resolve_display_title(Some("   "), Some("   ")), None);
    }

    async fn memory_pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::db::migrations::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn workspace_disabled_round_trips_and_keeps_other_metadata() {
        let pool = memory_pool().await;
        let conv = create(&pool, None).await.unwrap();
        assert!(!workspace_disabled(&conv));

        sqlx::query("UPDATE conversations SET metadata = '{\"other\":1}' WHERE id = ?")
            .bind(&conv.id)
            .execute(&pool)
            .await
            .unwrap();
        set_workspace_disabled(&pool, &conv.id, true).await.unwrap();
        let off = get(&pool, &conv.id).await.unwrap().unwrap();
        assert!(workspace_disabled(&off));
        assert_eq!(off.metadata.as_ref().unwrap()["other"], 1);
        assert_eq!(
            fork_metadata(&off).as_deref(),
            Some("{\"workspaceDisabled\":true}")
        );

        set_workspace_disabled(&pool, &conv.id, false)
            .await
            .unwrap();
        let on = get(&pool, &conv.id).await.unwrap().unwrap();
        assert!(!workspace_disabled(&on));
        assert_eq!(on.metadata.as_ref().unwrap()["other"], 1);
        assert_eq!(fork_metadata(&on), None);
    }

    #[tokio::test]
    async fn chat_browser_round_trips_and_keeps_other_metadata() {
        let pool = memory_pool().await;
        let conv = create(&pool, None).await.unwrap();
        assert_eq!(chat_browser(&conv), ChatBrowser::default());

        set_workspace_disabled(&pool, &conv.id, true).await.unwrap();
        set_chat_browser(&pool, &conv.id, true, true).await.unwrap();
        set_chat_browser_sites(&pool, &conv.id, &["github.com".to_string()])
            .await
            .unwrap();
        let row = get(&pool, &conv.id).await.unwrap().unwrap();
        assert_eq!(
            chat_browser(&row),
            ChatBrowser {
                use_browser: true,
                act: true,
                sites: vec!["github.com".into()],
                pace: None,
            }
        );
        assert!(workspace_disabled(&row));
        assert_eq!(
            row.metadata.as_ref().unwrap()["browser"],
            serde_json::json!({ "use": true, "act": true, "sites": ["github.com"] })
        );

        // The switches keep the sites; act can't be on without use.
        set_chat_browser(&pool, &conv.id, false, true)
            .await
            .unwrap();
        let off = get(&pool, &conv.id).await.unwrap().unwrap();
        assert_eq!(
            chat_browser(&off),
            ChatBrowser {
                use_browser: false,
                act: false,
                sites: vec!["github.com".into()],
                pace: None,
            }
        );

        // Adding a site once, however often it's added.
        add_chat_browser_site(&pool, &conv.id, "*").await.unwrap();
        add_chat_browser_site(&pool, &conv.id, "*").await.unwrap();
        let more = get(&pool, &conv.id).await.unwrap().unwrap();
        assert_eq!(chat_browser(&more).sites, vec!["github.com", "*"]);

        // The chat's own pace is kept beside the rest, and cleared back to
        // following Settings.
        use crate::browser::pace::Pace;
        set_chat_browser_pace(&pool, &conv.id, Some(Pace::Fast))
            .await
            .unwrap();
        let fast = chat_browser(&get(&pool, &conv.id).await.unwrap().unwrap());
        assert_eq!(fast.pace, Some(Pace::Fast));
        assert_eq!(fast.sites, vec!["github.com", "*"]);
        set_chat_browser(&pool, &conv.id, true, false)
            .await
            .unwrap();
        let kept = get(&pool, &conv.id).await.unwrap().unwrap();
        assert_eq!(chat_browser(&kept).pace, Some(Pace::Fast));
        assert_eq!(kept.metadata.as_ref().unwrap()["browser"]["pace"], "fast");
        set_chat_browser_pace(&pool, &conv.id, None).await.unwrap();
        let cleared = get(&pool, &conv.id).await.unwrap().unwrap();
        assert_eq!(chat_browser(&cleared).pace, None);
    }

    #[tokio::test]
    async fn a_fork_keeps_the_browser_switches_but_not_the_sites() {
        let pool = memory_pool().await;
        let conv = create(&pool, None).await.unwrap();
        assert_eq!(fork_metadata(&conv), None);

        set_chat_browser(&pool, &conv.id, true, true).await.unwrap();
        set_chat_browser_sites(&pool, &conv.id, &["*".to_string()])
            .await
            .unwrap();
        let row = get(&pool, &conv.id).await.unwrap().unwrap();
        let forked: serde_json::Value =
            serde_json::from_str(&fork_metadata(&row).unwrap()).unwrap();
        assert_eq!(
            forked,
            serde_json::json!({ "browser": { "use": true, "act": true } })
        );

        set_workspace_disabled(&pool, &conv.id, true).await.unwrap();
        set_chat_browser(&pool, &conv.id, true, false)
            .await
            .unwrap();
        let row = get(&pool, &conv.id).await.unwrap().unwrap();
        let forked: serde_json::Value =
            serde_json::from_str(&fork_metadata(&row).unwrap()).unwrap();
        assert_eq!(
            forked,
            serde_json::json!({ "workspaceDisabled": true, "browser": { "use": true, "act": false } })
        );

        // A pace of its own carries over too.
        set_chat_browser_pace(&pool, &conv.id, Some(crate::browser::pace::Pace::Fast))
            .await
            .unwrap();
        let row = get(&pool, &conv.id).await.unwrap().unwrap();
        let forked: serde_json::Value =
            serde_json::from_str(&fork_metadata(&row).unwrap()).unwrap();
        assert_eq!(forked["browser"]["pace"], "fast");

        // Off: nothing of the browser carries over.
        set_chat_browser(&pool, &conv.id, false, false)
            .await
            .unwrap();
        let row = get(&pool, &conv.id).await.unwrap().unwrap();
        assert_eq!(
            fork_metadata(&row).as_deref(),
            Some("{\"workspaceDisabled\":true}")
        );
    }

    #[tokio::test]
    async fn turning_workspace_back_on_leaves_null_metadata_null() {
        let pool = memory_pool().await;
        let conv = create(&pool, None).await.unwrap();
        set_workspace_disabled(&pool, &conv.id, false)
            .await
            .unwrap();
        let row = get(&pool, &conv.id).await.unwrap().unwrap();
        assert!(row.metadata.is_none());
    }

    async fn add_message(pool: &SqlitePool, conversation_id: &str) {
        sqlx::query(
            "INSERT INTO messages (id, conversation_id, role, created_at) VALUES (?, ?, 'user', ?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(conversation_id)
        .bind(now_iso8601())
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn delete_if_empty_chat_deletes_only_a_chat_with_nothing_in_it() {
        let pool = memory_pool().await;
        let empty = create(&pool, None).await.unwrap();
        // Toggles alone do not make a chat worth keeping.
        set_workspace_disabled(&pool, &empty.id, true)
            .await
            .unwrap();
        assert!(delete_if_empty_chat(&pool, &empty.id).await.unwrap());
        assert!(get(&pool, &empty.id).await.unwrap().is_none());
        // Gone already: nothing to delete.
        assert!(!delete_if_empty_chat(&pool, &empty.id).await.unwrap());

        let said = create(&pool, None).await.unwrap();
        add_message(&pool, &said.id).await;
        assert!(!delete_if_empty_chat(&pool, &said.id).await.unwrap());

        let named = create(&pool, Some("Ideas")).await.unwrap();
        assert!(!delete_if_empty_chat(&pool, &named.id).await.unwrap());

        let pinned = create(&pool, None).await.unwrap();
        set_pinned(&pool, &pinned.id, true).await.unwrap();
        assert!(!delete_if_empty_chat(&pool, &pinned.id).await.unwrap());

        let scheduled = create(&pool, None).await.unwrap();
        sqlx::query(
            "UPDATE conversations SET metadata = '{\"scheduled\":{\"runId\":\"r\"}}' WHERE id = ?",
        )
        .bind(&scheduled.id)
        .execute(&pool)
        .await
        .unwrap();
        assert!(!delete_if_empty_chat(&pool, &scheduled.id).await.unwrap());

        let deck_chat = create(&pool, None).await.unwrap();
        set_kind(&pool, &deck_chat.id, "deck").await.unwrap();
        assert!(!delete_if_empty_chat(&pool, &deck_chat.id).await.unwrap());

        let with_file = create(&pool, None).await.unwrap();
        sqlx::query(
            "INSERT INTO attachments (id, conversation_id, path, mime_type, size_bytes, created_at) \
             VALUES ('a1', ?, 'x/a1', 'text/plain', 1, ?)",
        )
        .bind(&with_file.id)
        .bind(now_iso8601())
        .execute(&pool)
        .await
        .unwrap();
        assert!(!delete_if_empty_chat(&pool, &with_file.id).await.unwrap());

        for kept in [&said, &named, &pinned, &scheduled, &deck_chat, &with_file] {
            assert!(get(&pool, &kept.id).await.unwrap().is_some());
        }
    }

    #[tokio::test]
    async fn delete_empty_chats_sweeps_all_but_the_one_kept() {
        let pool = memory_pool().await;
        let a = create(&pool, None).await.unwrap();
        let b = create(&pool, None).await.unwrap();
        let open = create(&pool, None).await.unwrap();
        let said = create(&pool, None).await.unwrap();
        add_message(&pool, &said.id).await;

        let mut gone = delete_empty_chats(&pool, Some(&open.id)).await.unwrap();
        gone.sort();
        let mut want = vec![a.id.clone(), b.id.clone()];
        want.sort();
        assert_eq!(gone, want);
        assert!(get(&pool, &open.id).await.unwrap().is_some());
        assert!(get(&pool, &said.id).await.unwrap().is_some());

        assert_eq!(
            delete_empty_chats(&pool, None).await.unwrap(),
            vec![open.id]
        );
        assert!(get(&pool, &said.id).await.unwrap().is_some());
    }
}
