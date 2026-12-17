//! Chat / stream commands: provider streaming, mock streams, conversation CRUD,
//! and message loading.

use crate::{
    connector_runtime::ConnectorRuntimeManager,
    conversation_export::{self, ConversationExportResult, ExportFormat},
    db::repository::{conversations, messages, reply_versions},
    encryption::Encryption,
    state::AppState,
    stream_manager::{StreamHandle, StreamManager},
};
use provider_core::schema::{
    Conversation, ConversationSummary, GenerationControls, Message, MessageRole, ProviderEvent,
    ProviderRequest,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::{ipc::Channel, State};
use tokio::time::sleep;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Shared types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockStreamRequest {
    pub request_id: String,
    pub conversation_id: String,
    pub prompt: String,
    pub chunks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StreamEvent {
    MessageStart {
        request_id: String,
        index: usize,
    },
    ContentDelta {
        request_id: String,
        index: usize,
        content: String,
    },
    MessageComplete {
        request_id: String,
        index: usize,
        finish_reason: String,
    },
    Error {
        request_id: String,
        index: usize,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelChatStreamRequest {
    pub request_id: String,
    pub conversation_id: Option<String>,
}

fn conversation_for_ipc(enc: &Encryption, conv: Conversation) -> Result<Conversation, String> {
    conversations::reveal_user_instructions(enc, conv).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Provider streaming
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn validate_provider_credentials(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<(), String> {
    StreamManager::validate_credentials(state.inner(), &provider_id).await
}

#[tauri::command]
pub async fn list_provider_models(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<Vec<provider_core::schema::ModelInfo>, String> {
    StreamManager::list_models(state.inner(), &provider_id).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn start_chat_stream(
    state: State<'_, AppState>,
    stream_manager: State<'_, StreamManager>,
    runtime: State<'_, ConnectorRuntimeManager>,
    request: ProviderRequest,
    channel: Channel<ProviderEvent>,
    runtime_channel: Channel<provider_core::schema::ConnectorRuntimeEvent>,
    agent: Option<String>,
    provider: Option<String>,
) -> Result<StreamHandle, String> {
    crate::agents::handoff::start_chat_turn(
        stream_manager.inner(),
        state.inner(),
        runtime.inner(),
        request,
        channel,
        runtime_channel,
        agent,
        provider,
    )
    .await
}

#[tauri::command]
pub async fn cancel_chat_stream(
    state: State<'_, AppState>,
    stream_manager: State<'_, StreamManager>,
    runtime: State<'_, ConnectorRuntimeManager>,
    request: CancelChatStreamRequest,
) -> Result<(), String> {
    runtime.deny_all_pending();
    match stream_manager
        .cancel_stream(
            state.inner(),
            &request.request_id,
            request.conversation_id.as_deref(),
        )
        .await?
    {
        true => Ok(()),
        false => Err(format!("No active stream found for {}", request.request_id)),
    }
}

/// The reply running in a conversation, if any. A window that was reloaded has
/// lost the request id; this is how it finds the turn again (to show Stop and
/// the question the turn is waiting on).
#[tauri::command]
pub async fn get_active_turn(
    stream_manager: State<'_, StreamManager>,
    conversation_id: String,
) -> Result<Option<crate::stream_manager::ActiveTurn>, String> {
    Ok(stream_manager.active_turn(&conversation_id))
}

/// Stop the reply running in a conversation without knowing its request id.
#[tauri::command]
pub async fn cancel_conversation_turn(
    state: State<'_, AppState>,
    stream_manager: State<'_, StreamManager>,
    runtime: State<'_, ConnectorRuntimeManager>,
    conversation_id: String,
) -> Result<bool, String> {
    runtime.deny_all_pending();
    stream_manager
        .cancel_conversation_turn(state.inner(), &conversation_id)
        .await
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteerChatStreamRequest {
    pub request_id: String,
    pub conversation_id: Option<String>,
    pub text: String,
}

/// Soft-interrupt an agent turn and inject a steering user message. The turn
/// continues under the same canonical request id (t1-2).
#[tauri::command]
pub async fn steer_chat_stream(
    stream_manager: State<'_, StreamManager>,
    runtime: State<'_, ConnectorRuntimeManager>,
    request: SteerChatStreamRequest,
) -> Result<(), String> {
    let _ = request.conversation_id;
    runtime.deny_all_pending();
    stream_manager.steer_stream(&request.request_id, request.text)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitAskUserRequest {
    pub tool_call_id: String,
    pub answers: serde_json::Value,
}

#[tauri::command]
pub async fn submit_ask_user(
    stream_manager: State<'_, StreamManager>,
    request: SubmitAskUserRequest,
) -> Result<(), String> {
    stream_manager.submit_ask_user(&request.tool_call_id, request.answers)
}

#[tauri::command]
pub async fn get_conversation_messages(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<Message>, String> {
    messages::load_conversation_messages(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_conversation_compaction(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<crate::db::repository::compactions::ConversationCompaction>, String> {
    crate::db::repository::compactions::latest_for_conversation(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())
}

/// Summarize older turns when context is near the model window. Returns `None`
/// when guards skip (too few turns, incomplete tools, disabled, etc.).
#[tauri::command]
pub async fn compact_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<crate::db::repository::compactions::ConversationCompaction>, String> {
    crate::context_compact::compact_conversation(&state, &conversation_id).await
}

/// A saved turn's events with their save times, and when each of its tool
/// calls finished: what a reloaded chat needs to replay the turn with the
/// durations it showed live instead of the few milliseconds the replay takes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestEventLog {
    pub events: Vec<crate::db::repository::event_log::LoggedProviderEvent>,
    /// `tool_call_id` -> `completed_at` (ISO-8601).
    pub tool_finished_at: std::collections::HashMap<String, String>,
}

#[tauri::command]
pub async fn get_request_event_log(
    state: State<'_, AppState>,
    conversation_id: String,
    request_id: String,
) -> Result<RequestEventLog, String> {
    request_event_log(&state, &conversation_id, &request_id).await
}

/// [`get_request_event_log`] without the IPC wrapper.
pub async fn request_event_log(
    state: &AppState,
    conversation_id: &str,
    request_id: &str,
) -> Result<RequestEventLog, String> {
    let events = crate::db::repository::event_log::load_logged_events(
        &state.db,
        conversation_id,
        request_id,
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut tool_finished_at: std::collections::HashMap<String, String> =
        crate::db::repository::tool_calls::completion_times_for_request(&state.db, request_id)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
    // The tool calls of the helpers the turn handed work to (and of theirs)
    // ran under their own requests; their ticks come back with the lead's.
    if let (Some(first), Some(last)) = (events.first(), events.last()) {
        let helpers = crate::db::repository::agent_calls::helper_request_ids(
            &state.db,
            conversation_id,
            request_id,
            &first.at,
            &last.at,
        )
        .await
        .map_err(|e| e.to_string())?;
        for helper_request in helpers {
            tool_finished_at.extend(
                crate::db::repository::tool_calls::completion_times_for_request(
                    &state.db,
                    &helper_request,
                )
                .await
                .map_err(|e| e.to_string())?,
            );
        }
    }
    Ok(RequestEventLog {
        events,
        tool_finished_at,
    })
}

// ---------------------------------------------------------------------------
// Conversation CRUD
// ---------------------------------------------------------------------------

/// Start a chat, in a project when `folder_id` is given. Its working folder is
/// the project's, else the Settings default when workspace tools are on.
#[tauri::command]
pub async fn create_conversation(
    state: State<'_, AppState>,
    title: Option<String>,
    folder_id: Option<String>,
) -> Result<Conversation, String> {
    let created = conversations::create(&state.db, title.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    let mut has_root = false;
    if let Some(folder_id) = folder_id.as_deref() {
        has_root =
            crate::db::repository::projects::place_new_chat(&state.db, &created.id, folder_id)
                .await
                .map_err(|e| e.to_string())?;
    }
    let settings = state.settings().unwrap_or_default();
    if !has_root
        && settings.workspace_tools_enabled
        && settings.workspace_tools_consent_acknowledged
    {
        if let Some(root) = settings
            .workspace_root
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            conversations::set_workspace_root(&state.db, &created.id, Some(root))
                .await
                .map_err(|e| e.to_string())?;
            has_root = true;
        }
    }
    if !has_root && folder_id.is_none() {
        return Ok(created);
    }
    conversations::get(&state.db, &created.id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "conversation not found after create".to_string())
        .and_then(|c| conversation_for_ipc(&state.encryption, c))
}

#[tauri::command]
pub async fn list_conversations(
    state: State<'_, AppState>,
) -> Result<Vec<ConversationSummary>, String> {
    conversations::list(&state.db)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<Conversation>, String> {
    match conversations::get(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())?
    {
        Some(conv) => Ok(Some(conversation_for_ipc(&state.encryption, conv)?)),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn delete_conversation(
    state: State<'_, AppState>,
    stream_manager: State<'_, StreamManager>,
    conversation_id: String,
) -> Result<(), String> {
    // Its browser tab goes with it.
    stream_manager.chat_browsers().close(&conversation_id);
    // Its background commands stop.
    crate::chat_processes::forget_conversation(&conversation_id);
    // And its saved file changes (undo).
    if let Some(store) = crate::checkpoints::store() {
        store.forget(&conversation_id);
    }
    conversations::delete_with_files(
        &state.db,
        &state.paths.artifacts,
        &state.paths.attachments,
        &conversation_id,
    )
    .await
    .map_err(|e| e.to_string())
}

/// Delete a chat the user is leaving if they never put anything in it (see
/// `conversations::delete_if_empty_chat`). A chat with a turn running is
/// kept: its first message may not be saved yet. Returns whether it went.
#[tauri::command]
pub async fn discard_empty_conversation(
    state: State<'_, AppState>,
    stream_manager: State<'_, StreamManager>,
    conversation_id: String,
) -> Result<bool, String> {
    if stream_manager.turn_holder(&conversation_id).is_some() {
        return Ok(false);
    }
    let deleted = conversations::delete_if_empty_chat(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    if deleted {
        stream_manager.chat_browsers().close(&conversation_id);
        crate::chat_processes::forget_conversation(&conversation_id);
    }
    Ok(deleted)
}

#[tauri::command]
pub async fn set_conversation_title(
    state: State<'_, AppState>,
    conversation_id: String,
    title: String,
) -> Result<(), String> {
    conversations::set_title(&state.db, &conversation_id, &title)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_conversation_pinned(
    state: State<'_, AppState>,
    conversation_id: String,
    pinned: bool,
) -> Result<(), String> {
    conversations::set_pinned(&state.db, &conversation_id, pinned)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_conversation_archived(
    state: State<'_, AppState>,
    conversation_id: String,
    archived: bool,
) -> Result<(), String> {
    conversations::set_archived(&state.db, &conversation_id, archived)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_conversation_folder(
    state: State<'_, AppState>,
    conversation_id: String,
    folder_id: Option<String>,
) -> Result<(), String> {
    conversations::set_folder(&state.db, &conversation_id, folder_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_conversation_folders(
    state: State<'_, AppState>,
) -> Result<Vec<conversations::ConversationFolder>, String> {
    conversations::list_folders(&state.db)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn create_conversation_folder(
    state: State<'_, AppState>,
    name: String,
) -> Result<conversations::ConversationFolder, String> {
    conversations::create_folder(&state.db, &name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rename_conversation_folder(
    state: State<'_, AppState>,
    folder_id: String,
    name: String,
) -> Result<conversations::ConversationFolder, String> {
    conversations::rename_folder(&state.db, &folder_id, &name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_conversation_folder(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<(), String> {
    conversations::delete_folder(&state.db, &folder_id)
        .await
        .map_err(|e| e.to_string())
}

/// A working folder must be an absolute path to an existing directory.
pub(crate) fn checked_workspace_root(path: &str) -> Result<&str, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("workspace_root must not be empty".into());
    }
    let p = std::path::Path::new(trimmed);
    if !p.is_absolute() {
        return Err("workspace_root must be an absolute path".into());
    }
    if !p.is_dir() {
        return Err("workspace_root must be an existing directory".into());
    }
    Ok(trimmed)
}

/// Bind a workspace folder to a conversation, or turn folder access off for
/// it. `workspace_root` must be an absolute existing directory; binding one
/// also turns folder access back on. `null` clears the chat's folder and turns
/// folder access off for this chat, so the Settings default no longer applies
/// to it either (`conversations::WORKSPACE_DISABLED_KEY`). Never changes the
/// Settings default.
#[tauri::command]
pub async fn set_conversation_workspace(
    state: State<'_, AppState>,
    conversation_id: String,
    workspace_root: Option<String>,
) -> Result<Conversation, String> {
    if let Some(ref path) = workspace_root {
        let trimmed = checked_workspace_root(path)?;
        conversations::set_workspace_root(&state.db, &conversation_id, Some(trimmed))
            .await
            .map_err(|e| e.to_string())?;
        conversations::set_workspace_disabled(&state.db, &conversation_id, false)
            .await
            .map_err(|e| e.to_string())?;
    } else {
        conversations::set_workspace_root(&state.db, &conversation_id, None)
            .await
            .map_err(|e| e.to_string())?;
        conversations::set_workspace_disabled(&state.db, &conversation_id, true)
            .await
            .map_err(|e| e.to_string())?;
    }
    conversations::get(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "conversation not found".to_string())
        .and_then(|c| conversation_for_ipc(&state.encryption, c))
}

/// Set or clear per-conversation generation controls and user instructions.
/// `null` on either field clears that override (inherit Settings). Does not
/// start a stream.
#[tauri::command]
pub async fn set_conversation_chat_settings(
    state: State<'_, AppState>,
    conversation_id: String,
    generation_controls: Option<GenerationControls>,
    user_instructions: Option<String>,
) -> Result<Conversation, String> {
    if let Some(ref controls) = generation_controls {
        crate::validation::validate_generation_controls(controls)?;
    }
    if let Some(ref text) = user_instructions {
        crate::validation::validate_user_instructions(text)?;
    }
    conversations::set_chat_settings(
        &state.db,
        &state.encryption,
        &conversation_id,
        generation_controls.as_ref(),
        user_instructions.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())?;
    conversations::get(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "conversation not found".to_string())
        .and_then(|c| conversation_for_ipc(&state.encryption, c))
}

#[tauri::command]
pub async fn delete_all_conversations(
    state: State<'_, AppState>,
    stream_manager: State<'_, StreamManager>,
) -> Result<Conversation, String> {
    stream_manager.chat_browsers().close_all();
    conversations::delete_all_with_files(
        &state.db,
        &state.paths.artifacts,
        &state.paths.attachments,
    )
    .await
    .map_err(|e| e.to_string())?;
    conversations::create(&state.db, None)
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Conversation export (t0-4)
// ---------------------------------------------------------------------------

/// Render the conversation as Markdown or JSON without writing a file. Used by
/// the clipboard "Copy as Markdown" path so it shares the canonical renderer
/// (and redaction) with the save-dialog export.
#[tauri::command]
pub async fn preview_conversation_export(
    state: State<'_, AppState>,
    conversation_id: String,
    format: ExportFormat,
) -> Result<String, String> {
    conversation_export::preview(&state.db, &conversation_id, format).await
}

/// Show a native save dialog and write the conversation there. `Ok(None)` means
/// the user cancelled — that is success, not an error. The renderer never
/// supplies a path (ADR-008).
#[tauri::command]
pub async fn export_conversation_dialog(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    conversation_id: String,
    format: ExportFormat,
    include_attachments: Option<bool>,
    dialog_title: String,
    filter_name: String,
) -> Result<Option<ConversationExportResult>, String> {
    // Dialog chrome arrives translated from the renderer: the native dialog is
    // outside the webview, so it cannot reach the catalog itself (D15).
    let include = include_attachments.unwrap_or(false);
    // Fail before the picker when there is nothing to export.
    let prepared = conversation_export::prepare(&state.db, &conversation_id, format).await?;
    let picked = pick_conversation_save_path(
        &app,
        format,
        &dialog_title,
        &filter_name,
        &prepared.suggested_filename,
    )
    .await?;
    export_conversation_dialog_impl(state.inner(), &conversation_id, format, include, picked).await
}

/// Post-picker half of [`export_conversation_dialog`]. Split out so cancel vs
/// write can be tested without driving the OS dialog (same shape as
/// `export_brand_config_dialog_impl`).
#[doc(hidden)]
pub async fn export_conversation_dialog_impl(
    state: &AppState,
    conversation_id: &str,
    format: ExportFormat,
    include_attachments: bool,
    picked: Option<std::path::PathBuf>,
) -> Result<Option<ConversationExportResult>, String> {
    let Some(path) = picked else {
        return Ok(None);
    };
    let result = conversation_export::export_to_path(
        &state.db,
        &state.paths.attachments,
        state.encryption.as_ref(),
        conversation_id,
        format,
        include_attachments,
        &path,
    )
    .await?;
    Ok(Some(result))
}

async fn pick_conversation_save_path(
    app: &tauri::AppHandle,
    format: ExportFormat,
    dialog_title: &str,
    filter_name: &str,
    suggested_filename: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = tokio::sync::oneshot::channel();
    // Title and filter name arrive already translated from the renderer, which
    // is the only side that knows the active language (D15).
    app.dialog()
        .file()
        .add_filter(filter_name, &[format.extension()])
        .set_file_name(suggested_filename)
        .set_title(dialog_title)
        .save_file(move |file_path| {
            let _ = tx.send(file_path);
        });

    let picked = rx
        .await
        .map_err(|_| "the file dialog closed without a response".to_string())?;
    picked
        .map(|file_path| {
            file_path
                .into_path()
                .map_err(|err| format!("failed to resolve the picked file path: {err}"))
        })
        .transpose()
}

// ---------------------------------------------------------------------------
// Message id resolution
// ---------------------------------------------------------------------------

/// Resolve the persisted assistant message id for a stream `request_id`. Used
/// when promoting artifacts so `source_message_id` matches reloaded messages.
#[tauri::command]
pub async fn get_message_id_by_request(
    state: State<'_, AppState>,
    request_id: String,
) -> Result<Option<String>, String> {
    messages::get_message_id_by_request(&state.db, &request_id)
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Full-text search (FTS5)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMessagesRequest {
    pub query: String,
    pub limit: Option<i64>,
}

/// Search all messages (and artifact titles) using the FTS5 index. Returns up
/// to `limit` results (default 20, capped at 100) ordered by relevance.
#[tauri::command]
pub async fn search_messages(
    state: State<'_, AppState>,
    request: SearchMessagesRequest,
) -> Result<Vec<crate::db::repository::search::SearchResult>, String> {
    let limit = request.limit.unwrap_or(20).clamp(1, 100);
    crate::db::repository::search::search_messages(&state.db, &request.query, limit)
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Usage analytics
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UsagePeriod {
    Today,
    ThisWeek,
    ThisMonth,
    AllTime,
}

#[tauri::command]
pub async fn get_usage_summary(
    state: State<'_, AppState>,
    period: UsagePeriod,
) -> Result<crate::db::repository::usage_summary::UsageSummaryResponse, String> {
    let period_str = match period {
        UsagePeriod::Today => "today",
        UsagePeriod::ThisWeek => "thisWeek",
        UsagePeriod::ThisMonth => "thisMonth",
        UsagePeriod::AllTime => "all",
    };
    let app = state.inner();
    crate::db::repository::usage_summary::get_usage_summary(&app.db, period_str, |p, m| {
        app.resolve_model_price(p, m)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Prices for several models of one provider, in the order asked, `None` for
/// an unpriced model. One call per picker or status line instead of one per
/// model; resolution is in-memory, so this never touches the network.
#[tauri::command]
pub async fn resolve_model_prices(
    state: State<'_, AppState>,
    provider_id: String,
    model_ids: Vec<String>,
) -> Result<Vec<Option<provider_core::schema::ResolvedModelPrice>>, String> {
    Ok(model_ids
        .iter()
        .map(|model_id| state.resolve_model_price(&provider_id, model_id))
        .collect())
}

/// Whether image attachments reach this model, by the same rule the send path
/// uses (`StreamManager::model_sees_images`: what the provider reports, else
/// the model-name rule), so the renderer's "images not sent" warning cannot
/// disagree with what is actually sent.
#[tauri::command]
pub async fn model_accepts_image_input(
    state: State<'_, AppState>,
    provider_id: String,
    model_id: String,
) -> Result<bool, String> {
    Ok(
        crate::stream_manager::StreamManager::model_sees_images(&state, &provider_id, &model_id)
            .await,
    )
}

/// How one stored attachment reaches this model: as an image, as a PDF the
/// model reads itself, as extracted text, or not at all (with a short English
/// `reason` such as "xlsx files" that the renderer builds its translated
/// sentence around). Decided from the stored bytes by the same rule
/// `vision::hydrate_request_for_vision` applies on send, so the composer's
/// chip cannot promise something the send path does not do.
#[tauri::command]
pub async fn attachment_delivery(
    state: State<'_, AppState>,
    provider_id: String,
    model_id: String,
    attachment_id: String,
) -> Result<crate::attachment_documents::AttachmentDelivery, String> {
    let att = crate::db::repository::attachments::get(&state.db, &attachment_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Attachment not found".to_string())?;
    let bytes = crate::db::repository::attachments::read_bytes(
        &state.paths.attachments,
        &state.encryption,
        &att.path,
    )
    .map_err(|e| e.to_string())?;
    let images_ok =
        crate::stream_manager::StreamManager::model_sees_images(&state, &provider_id, &model_id)
            .await;
    Ok(crate::attachment_documents::decide_delivery(
        &bytes,
        att.origin.as_deref(),
        Some(&att.mime_type),
        images_ok,
        state.model_accepts_pdf(&provider_id, &model_id),
    ))
}

/// Context windows (tokens) for several models of one provider, in the order
/// asked, from the bundled models.dev snapshot; `None` where it does not know.
/// The renderer falls back to its own family table for those.
#[tauri::command]
pub async fn resolve_context_windows(
    provider_id: String,
    model_ids: Vec<String>,
) -> Result<Vec<Option<u64>>, String> {
    Ok(model_ids
        .iter()
        .map(|model_id| provider_core::pricing::snapshot_context_window(&provider_id, model_id))
        .collect())
}

// ---------------------------------------------------------------------------
// Retry & Fork (Competitive Feature)
// ---------------------------------------------------------------------------

/// Before Retry: keep the last reply as an earlier version instead of deleting
/// it. Returns the user message the retry answers again (the frontend resends
/// it with the same id, so no second copy is stored).
#[tauri::command]
pub async fn prepare_retry(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<String>, String> {
    reply_versions::prepare_retry(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())
}

/// The replies in a conversation that have more than one version.
#[tauri::command]
pub async fn list_reply_versions(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<reply_versions::ReplyVersionInfo>, String> {
    reply_versions::list(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())
}

/// Make version `position` (1-based) of the last reply the one the chat uses.
#[tauri::command]
pub async fn select_reply_version(
    state: State<'_, AppState>,
    conversation_id: String,
    user_message_id: String,
    position: u32,
) -> Result<(), String> {
    reply_versions::select(&state.db, &conversation_id, &user_message_id, position)
        .await
        .map_err(|e| e.to_string())?;
    conversations::touch(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())
}

/// Every version of the reply to `user_message_id`, with its messages: Compare.
#[tauri::command]
pub async fn get_reply_versions(
    state: State<'_, AppState>,
    conversation_id: String,
    user_message_id: String,
) -> Result<Vec<reply_versions::ReplyVersion>, String> {
    reply_versions::versions(&state.db, &conversation_id, &user_message_id)
        .await
        .map_err(|e| e.to_string())
}

/// A new chat continuing from version `position` of a reply (Fork from this
/// version). Named like any fork.
#[tauri::command]
pub async fn fork_reply_version(
    state: State<'_, AppState>,
    conversation_id: String,
    user_message_id: String,
    position: u32,
) -> Result<Conversation, String> {
    let source = conversations::get(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    let label = match source.and_then(|c| c.title) {
        Some(title) => format!("Fork of {title}"),
        None => "Fork".to_string(),
    };
    reply_versions::fork_version(
        &state.db,
        &conversation_id,
        &user_message_id,
        position,
        Some(&label),
    )
    .await
    .map_err(|e| e.to_string())
    .and_then(|c| conversation_for_ipc(&state.encryption, c))
}

/// Remove the last assistant turn's messages/parts/event-log rows for a
/// conversation. Returns the number of remaining messages in the conversation.
#[tauri::command]
pub async fn remove_last_turn(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<i64, String> {
    conversations::remove_last_assistant_turn(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    let (count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM messages WHERE conversation_id = ? AND superseded_at IS NULL",
    )
    .bind(&conversation_id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(count)
}

/// Fork a conversation at a specific message. Returns the new conversation.
#[tauri::command]
pub async fn fork_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
    fork_message_id: String,
) -> Result<Conversation, String> {
    // Derive a label from the source conversation title
    let source = conversations::get(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    let label = match source.and_then(|c| c.title) {
        Some(title) => format!("Fork of {title}"),
        None => "Fork".to_string(),
    };
    conversations::fork_at(&state.db, &conversation_id, &fork_message_id, Some(&label))
        .await
        .map_err(|e| e.to_string())
        .and_then(|c| conversation_for_ipc(&state.encryption, c))
}

/// Result of [`prepare_message_edit`]: either the same conversation (tip truncate)
/// or a new fork (mid-thread). The frontend then sends the edited text.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareMessageEditResult {
    pub conversation: Conversation,
    /// `"in_place"` when the tip was truncated; `"forked"` when a branch was created.
    pub mode: PrepareMessageEditMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrepareMessageEditMode {
    InPlace,
    Forked,
}

/// Prepare a user-message edit-and-resend.
///
/// - Mid-thread (later user turns exist): exclusive fork before the message.
/// - Tip (no later user turns): truncate from the message in place.
///
/// Does not start a stream — the caller sends the new user text afterward.
#[tauri::command]
pub async fn prepare_message_edit(
    state: State<'_, AppState>,
    conversation_id: String,
    message_id: String,
) -> Result<PrepareMessageEditResult, String> {
    prepare_message_edit_impl(&state.db, &conversation_id, &message_id)
        .await
        .and_then(|mut result| {
            result.conversation = conversation_for_ipc(&state.encryption, result.conversation)?;
            Ok(result)
        })
}

/// Testable half of [`prepare_message_edit`] (no Tauri state).
pub async fn prepare_message_edit_impl(
    pool: &sqlx::SqlitePool,
    conversation_id: &str,
    message_id: &str,
) -> Result<PrepareMessageEditResult, String> {
    let msgs = messages::load_conversation_messages(pool, conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    let idx = msgs
        .iter()
        .position(|m| m.id == message_id)
        .ok_or_else(|| "message not found".to_string())?;
    let target = &msgs[idx];
    if target.role != MessageRole::User {
        return Err("can only edit user messages".into());
    }

    let has_later_user = msgs[idx + 1..].iter().any(|m| m.role == MessageRole::User);

    if has_later_user {
        let source = conversations::get(pool, conversation_id)
            .await
            .map_err(|e| e.to_string())?;
        let label = match source.and_then(|c| c.title) {
            Some(title) => format!("Edit of {title}"),
            None => "Edited chat".to_string(),
        };
        let fork = conversations::fork_before(pool, conversation_id, message_id, Some(&label))
            .await
            .map_err(|e| e.to_string())?;
        Ok(PrepareMessageEditResult {
            conversation: fork,
            mode: PrepareMessageEditMode::Forked,
        })
    } else {
        conversations::truncate_from(pool, conversation_id, message_id)
            .await
            .map_err(|e| e.to_string())?;
        let conversation = conversations::get(pool, conversation_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "conversation not found".to_string())?;
        Ok(PrepareMessageEditResult {
            conversation,
            mode: PrepareMessageEditMode::InPlace,
        })
    }
}

// ---------------------------------------------------------------------------
// Mock streams (UI development without a live provider)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn start_mock_stream(
    stream_manager: State<'_, StreamManager>,
    request: MockStreamRequest,
    channel: Channel<StreamEvent>,
) -> Result<StreamHandle, String> {
    let request_id = if request.request_id.trim().is_empty() {
        Uuid::new_v4().to_string()
    } else {
        request.request_id.trim().to_string()
    };
    // M1: mock streams register with the same StreamManager cancellation
    // registry as real provider streams.
    let cancel = stream_manager.register_stream(&request_id)?;
    let active = stream_manager.active_handle();
    let channel_request_id = request_id.clone();
    let chunks = request.chunks.clone();
    let chunk_count = chunks.len();

    tauri::async_runtime::spawn(async move {
        let _ = channel.send(StreamEvent::MessageStart {
            request_id: channel_request_id.clone(),
            index: 0,
        });

        for (index, chunk) in chunks.into_iter().enumerate() {
            if cancel.is_cancelled() {
                let _ = channel.send(StreamEvent::Error {
                    request_id: channel_request_id.clone(),
                    index,
                    message: "Stream cancelled by user".to_string(),
                });
                let _ = active
                    .lock()
                    .map(|mut guard| guard.remove(&channel_request_id));
                return;
            }

            let _ = channel.send(StreamEvent::ContentDelta {
                request_id: channel_request_id.clone(),
                index,
                content: chunk,
            });
            sleep(Duration::from_millis(120)).await;
        }

        let _ = channel.send(StreamEvent::MessageComplete {
            request_id: channel_request_id.clone(),
            index: chunk_count,
            finish_reason: "stop".to_string(),
        });
        let _ = active
            .lock()
            .map(|mut guard| guard.remove(&channel_request_id));
    });

    Ok(StreamHandle { request_id })
}

#[tauri::command]
pub async fn cancel_mock_stream(
    state: State<'_, AppState>,
    stream_manager: State<'_, StreamManager>,
    request_id: String,
) -> Result<(), String> {
    // M1: unified cancellation — mock streams live in the same registry.
    match stream_manager
        .cancel_stream(state.inner(), &request_id, None)
        .await?
    {
        true => Ok(()),
        false => Err(format!("No active stream found for {}", request_id)),
    }
}
