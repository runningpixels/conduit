//! Commands in chat (`chat_shell`): a chat's command level, the `shell` tool
//! for its turns, and the answer to a command card.

use provider_core::schema::{AppError, CommandLevel, ToolDefinition};
use serde::Serialize;
use tauri::State;

use crate::chat_shell;
use crate::db::repository::conversations;
use crate::state::AppState;

/// What the composer needs to show a chat's command switch.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatCommands {
    /// The chat's own level.
    pub level: CommandLevel,
    /// Settings → Computer → "Let chats run commands".
    pub allowed: bool,
    /// The chat's working folder, if it has one.
    pub folder: Option<String>,
    /// The shell commands would run in ("PowerShell 7").
    pub shell: Option<String>,
    /// Whether commands run in the sandbox on this computer.
    pub sandboxed: bool,
    /// The folder's "always allow" rules (`pnpm install *`).
    pub rules: Vec<String>,
}

async fn load(state: &AppState, conversation_id: &str) -> Result<ChatCommands, AppError> {
    let settings = state.settings()?;
    let conversation = conversations::get(&state.db, conversation_id)
        .await
        .map_err(|e| AppError::from(e.to_string()))?;
    let folder = crate::stream_manager::resolve_workspace_root(conversation.as_ref(), &settings);
    Ok(ChatCommands {
        level: conversation
            .as_ref()
            .map(conversations::chat_commands)
            .unwrap_or_default(),
        allowed: settings
            .workflow_computer
            .as_ref()
            .is_some_and(|c| c.chat_commands),
        rules: folder
            .as_deref()
            .map(chat_shell::rules::list)
            .unwrap_or_default(),
        folder,
        shell: chat_shell::find_shell().map(|s| s.label()),
        sandboxed: chat_shell::CAN_SANDBOX,
    })
}

/// A chat's command level and what it depends on.
#[tauri::command]
pub async fn get_chat_commands(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<ChatCommands, AppError> {
    load(&state, &conversation_id).await
}

/// Set a chat's command level.
#[tauri::command]
pub async fn set_chat_commands(
    state: State<'_, AppState>,
    conversation_id: String,
    level: CommandLevel,
) -> Result<ChatCommands, AppError> {
    conversations::ensure_exists(&state.db, &conversation_id)
        .await
        .map_err(|e| AppError::from(e.to_string()))?;
    conversations::set_chat_commands(&state.db, &conversation_id, level)
        .await
        .map_err(|e| AppError::from(e.to_string()))?;
    load(&state, &conversation_id).await
}

/// The `shell` tool for a chat's next turn, or nothing when it can't run
/// commands (turned off in Settings or for the chat, or no working folder).
#[tauri::command]
pub async fn chat_shell_tool(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<ToolDefinition>, AppError> {
    let commands = load(&state, &conversation_id).await?;
    if !commands.allowed || commands.level == CommandLevel::Off || commands.folder.is_none() {
        return Ok(None);
    }
    Ok(chat_shell::find_shell().map(|shell| chat_shell::tool_definition(&shell, commands.level)))
}

/// The command tools for a chat's next turn: `shell` and `shell_process`,
/// or none when it can't run commands.
#[tauri::command]
pub async fn chat_shell_tools(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<ToolDefinition>, AppError> {
    Ok(chat_shell_tool(state, conversation_id)
        .await?
        .map(|shell| vec![shell, crate::chat_processes::tool_definition()])
        .unwrap_or_default())
}

/// A chat's background processes, oldest first.
#[tauri::command]
pub fn list_chat_processes(conversation_id: String) -> Vec<crate::chat_processes::ProcessView> {
    crate::chat_processes::list(&conversation_id)
        .iter()
        .map(|p| p.view())
        .collect()
}

/// Stop a background process (`dismiss` false), or take a finished one off
/// the list (`dismiss` true).
#[tauri::command]
pub fn stop_chat_process(id: String, dismiss: Option<bool>) {
    if dismiss.unwrap_or(false) {
        crate::chat_processes::dismiss(&id);
    } else if let Some(p) = crate::chat_processes::get(&id) {
        p.stop();
    }
}

/// Answer the command card waiting on `tool_call_id`: run it or not, and
/// with `always` save the card's rule for the folder. `false` when no card
/// waits there.
#[tauri::command]
pub fn answer_command(
    stream_manager: State<'_, crate::stream_manager::StreamManager>,
    tool_call_id: String,
    run: bool,
    always: Option<bool>,
) -> bool {
    stream_manager.answer_command(&tool_call_id, run, always.unwrap_or(false))
}

/// Add (`add` true) or remove an "always allow" rule of the chat's folder.
#[tauri::command]
pub async fn change_chat_command_rule(
    state: State<'_, AppState>,
    conversation_id: String,
    rule: String,
    add: bool,
) -> Result<ChatCommands, AppError> {
    let commands = load(&state, &conversation_id).await?;
    let folder = commands
        .folder
        .ok_or_else(|| AppError::from("This chat has no working folder.".to_string()))?;
    chat_shell::rules::change(&folder, &rule, add).map_err(AppError::from)?;
    load(&state, &conversation_id).await
}
