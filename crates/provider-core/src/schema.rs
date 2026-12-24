use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use ts_rs::TS;

// =============================================================================
// Errors that cross the IPC boundary
// =============================================================================

/// An error a user will read, carried as a code the renderer can translate.
///
/// Rust does not translate. Standing up a second catalog here — `fluent`,
/// `rust-i18n`, its own locale plumbing and its own drift problem — would mean
/// two sources of truth for the same seven languages. Instead the code travels
/// and the renderer formats it against the catalog it already has (D9).
///
/// `fallback` is always populated with English. It is what the user sees when
/// the renderer meets a code it does not know: a build where Rust is newer
/// than the catalog degrades to an English sentence rather than to
/// `error.validation.temperatureRange` rendered raw into a dialog.
///
/// The `From<String>` impl below is what makes the migration survivable. Every
/// one of the ~137 existing `Err("…".to_string())` sites keeps compiling and
/// keeps behaving exactly as it does today, landing on `error.unknown` with
/// its original text as the fallback. Commands move to `AppError` file by
/// file, and only the triaged subset (D10) is given a real code — the rest are
/// internal invariants that mean "a bug", and translating those helps nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_error.ts"
)]
pub struct AppError {
    /// A catalog key, e.g. `error.validation.temperatureRange`.
    pub code: String,
    /// Values the message interpolates. `BTreeMap` so the order is stable and
    /// two identical errors serialize identically, which keeps tests honest.
    pub params: BTreeMap<String, String>,
    /// English, always. Rendered verbatim if `code` is unknown to the catalog.
    pub fallback: String,
}

/// The code every unconverted error lands on.
pub const ERROR_UNKNOWN: &str = "error.unknown";

impl AppError {
    /// A coded error. `fallback` must be the English sentence, because it is
    /// what a renderer that does not know this code will show.
    pub fn new(code: &str, fallback: impl Into<String>) -> Self {
        AppError {
            code: code.to_string(),
            params: BTreeMap::new(),
            fallback: fallback.into(),
        }
    }

    /// Add an interpolation value. Chainable:
    /// `AppError::new(…, …).with("max", "8")`.
    pub fn with(mut self, key: &str, value: impl Into<String>) -> Self {
        self.params.insert(key.to_string(), value.into());
        self
    }
}

impl From<String> for AppError {
    fn from(message: String) -> Self {
        AppError {
            code: ERROR_UNKNOWN.to_string(),
            params: BTreeMap::new(),
            fallback: message,
        }
    }
}

impl From<&str> for AppError {
    fn from(message: &str) -> Self {
        AppError::from(message.to_string())
    }
}

impl std::fmt::Display for AppError {
    /// The English text. Rust-side logging and any `.to_string()` that still
    /// expects a plain message keep working unchanged.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.fallback)
    }
}

impl std::error::Error for AppError {}

// =============================================================================
// Message and Content Types
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/message_role.ts"
)]
pub enum MessageRole {
    System,
    Developer,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/message_part_kind.ts"
)]
pub enum MessagePartKind {
    Text,
    ToolCall,
    ToolResult,
    ArtifactReference,
    AttachmentReference,
    Reasoning,
    Image,
    File,
    /// A `#` reference to a document in the local knowledge base (t1-8 P2 D8).
    /// Carries `{ documentId, title, collectionId, collectionName }` in
    /// `metadata`; `content` and `attachmentId` are absent. Persisted with the
    /// message and hydrated back (so it survives reload, retry, edit-and-
    /// resend, and fork), but never sent to a provider — every adapter drops
    /// it the same way it keeps only what that provider accepts.
    KnowledgeReference,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/message_part.ts"
)]
pub struct MessagePart {
    pub id: String,
    pub message_id: String,
    pub index: u32,
    pub kind: MessagePartKind,
    #[ts(optional)]
    pub content: Option<String>,
    #[ts(optional)]
    pub mime_type: Option<String>,
    #[ts(optional)]
    pub tool_call_id: Option<String>,
    #[ts(optional)]
    pub artifact_id: Option<String>,
    #[ts(optional)]
    pub attachment_id: Option<String>,
    #[ts(optional)]
    pub blob_ref: Option<String>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub metadata: Option<serde_json::Value>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/message.ts"
)]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    pub role: MessageRole,
    #[ts(optional)]
    pub author_label: Option<String>,
    #[ts(optional)]
    pub provider_message_id: Option<String>,
    /// Stream `request_id` for assistant turns; used to replay rich UI from the event log.
    #[ts(optional)]
    pub request_id: Option<String>,
    // `interrupted_at` is nullable (always emitted, `null` when uninterrupted)
    // rather than merely optional — the shell distinguishes "field absent" from
    // "message was never interrupted".
    #[ts(optional)]
    pub interrupted_at: Option<String>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub metadata: Option<serde_json::Value>,
    pub parts: Vec<MessagePart>,
    pub created_at: String,
}

/// A conversation row. Phase 3 local persistence; `cloud_id` and `sync_state`
/// are nullable so local-only operation never depends on cloud concepts
/// (Phase 7 fills them).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/conversation.ts"
)]
pub struct Conversation {
    pub id: String,
    #[ts(optional)]
    pub title: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[ts(optional)]
    pub cloud_id: Option<String>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub metadata: Option<serde_json::Value>,
    /// Absolute path to the workspace folder bound to this conversation.
    /// When set, workspace agent tools use this root (after consent) even if
    /// the global settings default is off or different.
    #[serde(default)]
    #[ts(optional)]
    pub workspace_root: Option<String>,
    /// Per-conversation generation-parameter override. `None` inherits
    /// `AppSettings.generation_controls`. Set keys win over the app default.
    #[serde(default)]
    #[ts(optional)]
    pub generation_controls: Option<GenerationControls>,
    /// Per-conversation user instructions. `None` inherits
    /// `AppSettings.user_instructions`. Stored encrypted when encryption-at-rest
    /// is On (IPC always returns plaintext).
    #[serde(default)]
    #[ts(optional)]
    pub user_instructions: Option<String>,
}

/// A history-rail entry: a conversation plus enough derived state (message
/// count, last message preview) to render without a second round-trip.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/conversation_summary.ts"
)]
pub struct ConversationSummary {
    pub id: String,
    #[ts(optional)]
    pub title: Option<String>,
    /// Label for the history rail: the explicit title, else the first words of
    /// the first user prompt.
    ///
    /// `None` when there is neither — a chat with no title and nothing said in
    /// it yet. Rust deliberately does **not** substitute "Untitled chat" here:
    /// that is a sentence shown to a user, and the language it should be in is
    /// decided in the renderer, which is the same split D9 makes for errors.
    /// Every other string on this type is either the user's own words or a
    /// database value, so this was the one field that had an opinion about
    /// English.
    #[ts(optional)]
    pub display_title: Option<String>,
    pub updated_at: String,
    pub message_count: u32,
    #[ts(optional)]
    pub last_message_preview: Option<String>,
    /// If this conversation is a fork of another, the source conversation's id.
    #[ts(optional)]
    pub forked_from_conversation_id: Option<String>,
    /// When set, the chat is pinned to the top of the history rail.
    #[serde(default)]
    #[ts(optional)]
    pub pinned_at: Option<String>,
    /// When set, the chat is hidden from the default rail (search still finds it).
    #[serde(default)]
    #[ts(optional)]
    pub archived_at: Option<String>,
    /// One-level folder this chat belongs to, if any.
    #[serde(default)]
    #[ts(optional)]
    pub folder_id: Option<String>,
    /// Denormalized folder name for the rail and search badges.
    #[serde(default)]
    #[ts(optional)]
    pub folder_name: Option<String>,
    /// Set when a scheduled task's run wrote this chat (its `scheduled`
    /// metadata), so the rail can mark it.
    #[serde(default)]
    #[ts(optional)]
    pub scheduled: Option<bool>,
}

// =============================================================================
// Provider Request/Response Types
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tool_choice.ts"
)]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Specific { tool_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/generation_controls.ts"
)]
pub struct GenerationControls {
    #[ts(optional)]
    pub temperature: Option<f32>,
    #[ts(optional)]
    pub top_p: Option<f32>,
    #[ts(optional)]
    pub max_tokens: Option<u32>,
    #[ts(optional)]
    pub stop_sequences: Option<Vec<String>>,
    #[ts(optional)]
    pub tool_choice: Option<ToolChoice>,
    /// How much the model should reason, for models that let the request set
    /// it. Unset leaves the model its default. The agent loop sets `Low` to
    /// retry a round whose reasoning used the whole output limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reasoning_effort: Option<ReasoningEffort>,
    /// `Some(false)` asks the model for at most one tool call per response
    /// (sent only when the request carries tools). Draft turns set it so each
    /// section lands in the editor as soon as it is written. Unset or
    /// `Some(true)` leaves the provider's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub parallel_tool_calls: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/reasoning_effort.ts"
)]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
}

impl ReasoningEffort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/response_format_hint.ts"
)]
pub struct ResponseFormatHint {
    pub kind: String, // "text" | "json" | "structured"
    #[ts(optional)]
    pub schema_name: Option<String>,
}

// =============================================================================
// Agent Web Search — hosted-tool request types (Phase 7 / M-WebSearch)
//
// Conduit does not crawl, index, or proxy
// the web; web search is a provider-hosted tool. The renderer carries the
// per-turn config in `ProviderRequest.web_search`; the adapter decides how to
// serialize it (e.g. OpenAI's Responses API uses `{"type":"web_search", ...}`
// rather than a function tool).
// =============================================================================

/// Where web search runs when the user opts in for a turn.
///
/// `Auto` picks provider-hosted search when the active provider/endpoint
/// supports it (OpenAI, Gemini, Anthropic), otherwise Conduit's configured
/// local backend. A turn must never inject both hosted search and the local
/// `web_search` function tool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/web_search_mode.ts"
)]
pub enum WebSearchMode {
    #[default]
    Auto,
    /// Always use the provider's hosted search tool (OpenAI `web_search`,
    /// Gemini `google_search`, Anthropic `web_search_20250305`). Unsupported
    /// endpoints emit `SearchUnavailable`.
    Hosted,
    /// Always use Conduit's local search builtin (Exa / Tavily / Brave /
    /// SearXNG / DuckDuckGo) + `web_fetch`. Never injects hosted search, even on
    /// OpenAI/Gemini/Anthropic.
    Local,
}

/// Which HTTP API the local `web_search` builtin calls.
///
/// Distinct from [`WebSearchMode`]: mode chooses hosted vs local; this chooses
/// the local provider. Exa works without a key (rate-limited); keys for
/// Exa/Tavily/Brave/SearXNG/AI/ML API live in the credential store, not in
/// this struct.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/local_search_backend.ts"
)]
pub enum LocalSearchBackend {
    /// Exa's hosted search, keyless by default. The default since 1.0.0-rc.5:
    /// DuckDuckGo Instant Answer rarely returns real results.
    #[default]
    Exa,
    Duckduckgo,
    Tavily,
    Brave,
    Searxng,
    /// AI/ML API's `web/search` tool, billed to the user's AI/ML API account.
    Aimlapi,
}

/// How much search-result context the model sees before generating a response.
/// Provider-specific; the adapter maps it onto the hosted tool's wire field
/// (OpenAI: `search_context_size` on the `web_search` tool object).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/search_context_size.ts"
)]
pub enum SearchContextSize {
    Low,
    Medium,
    High,
}

/// Returned-token budget for hosted web search. GPT-5+ reasoning only on
/// OpenAI's hosted `web_search`; other providers may ignore. `Default` matches
/// the provider's standard returned-token cap; `Unlimited` removes it for
/// long research runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/return_token_budget.ts"
)]
pub enum ReturnTokenBudget {
    #[default]
    Default,
    Unlimited,
}

/// Domain allow/block filters for hosted web search. Each list is bounded by
/// the provider (OpenAI: up to 100 entries). Domain entries omit the
/// `http(s)://` prefix; validation lives at the trust boundary.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/web_search_filters.ts"
)]
pub struct WebSearchFilters {
    #[ts(optional)]
    pub allowed_domains: Option<Vec<String>>,
    #[ts(optional)]
    pub blocked_domains: Option<Vec<String>>,
}

/// Approximate user location for hosted web search localization. `country` is
/// ISO 3166-1 alpha-2 (e.g. "GB"). `city`/`region` are free-form strings; the
/// provider treats them as hints.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/user_location.ts"
)]
pub struct UserLocation {
    pub country: String,
    #[ts(optional)]
    pub city: Option<String>,
    #[ts(optional)]
    pub region: Option<String>,
}

/// Per-turn web search configuration. Adapters serialize this onto the
/// provider's hosted-search tool object (e.g. OpenAI's `web_search` tool).
///
/// `enabled = true` injects the hosted tool into the request. The remaining
/// fields are forwarded as-is; the provider validates the shape and rejects
/// malformed entries in-band (the OpenAI parser already surfaces them as
/// `ProviderEvent::Error`).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/web_search_request.ts"
)]
pub struct WebSearchRequest {
    pub enabled: bool,
    #[ts(optional)]
    pub search_context_size: Option<SearchContextSize>,
    #[ts(optional)]
    pub filters: Option<WebSearchFilters>,
    #[ts(optional)]
    pub external_web_access: Option<bool>,
    #[ts(optional)]
    pub return_token_budget: Option<ReturnTokenBudget>,
    #[ts(optional)]
    pub user_location: Option<UserLocation>,
    /// When true, ask the provider to return sources via
    /// `include: ["web_search_call.action.sources"]`. UI defaults to false;
    /// providers may rate-limit or charge more for sources.
    #[ts(optional)]
    pub include_sources: Option<bool>,
}

/// Whether workflow agents may use this computer (run commands and change
/// files in a workflow's folder), and the commands that always ask in every
/// workflow. Stored on `AppSettings`; absent means off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/workflow_computer_settings.ts"
)]
pub struct WorkflowComputerSettings {
    #[serde(default)]
    pub enabled: bool,
    /// Deny rules (`git push *`) every workflow's commands are checked against.
    #[serde(default)]
    pub deny: Vec<String>,
    /// The browser workflow agents use: `edge`, `chrome`, `brave` or
    /// `chromium`. Absent means Automatic (asked on first use when more than
    /// one is installed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub browser: Option<String>,
    /// How fast the agents' browser goes: `fast` (machine speed) or `human`
    /// (pauses and spacing like a careful person). Absent means Human.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pace: Option<String>,
    /// Whether chats may run commands in their working folder (the `shell`
    /// tool); each chat then picks its own [`CommandLevel`].
    #[serde(default)]
    #[ts(as = "Option<bool>", optional)]
    pub chat_commands: bool,
}

/// How a chat may run commands (`chat_shell`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/command_level.ts"
)]
pub enum CommandLevel {
    /// No `shell` tool.
    #[default]
    Off,
    /// Every command asks.
    Ask,
    /// Sandboxed commands run without asking.
    Folder,
    /// No sandbox and no asks, with internet. Risky commands still ask, and
    /// after outside content the turn drops back to sandboxed asks.
    Full,
}

/// Why a chat command asks first. The UI translates it by `code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "code",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/command_ask_reason.ts"
)]
pub enum CommandAskReason {
    /// The chat is set to ask before every command.
    EveryCommand,
    /// The command contains `word`, which deletes, resets or ends programs.
    Risky { word: String },
    /// The turn read outside content first (`what`, e.g. "2 web pages").
    ReadOutside {
        /// Web searches, pages and browser reads.
        web: u32,
        /// Connector tool results.
        connector: u32,
    },
    /// The chat holds an app somebody else made, whose text the model reads.
    ImportedApp,
    /// This computer can't sandbox commands yet.
    NotSandboxed,
    /// It failed in the sandbox; running it outside is offered.
    OutsideSandbox,
    /// It needs the internet, which the sandbox blocks, so it would run
    /// outside the sandbox.
    NeedsInternet,
}

/// A chat command waiting for the user, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/command_request.ts"
)]
pub struct CommandRequest {
    pub command: String,
    /// What the command is for, in the model's words.
    pub why: String,
    /// The folder it runs in.
    pub cwd: String,
    /// The shell, as named to the model ("PowerShell 7").
    pub shell: String,
    pub reason: CommandAskReason,
    /// Whether it would run in the sandbox.
    pub sandboxed: bool,
    /// Whether it would run with internet (outside the sandbox).
    #[serde(default)]
    #[ts(as = "Option<bool>", optional)]
    pub internet: bool,
    /// The rule "Always allow" would save for the folder (`pnpm install *`);
    /// absent when the command isn't one plain command, or the card is for a
    /// risky command or one after outside content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rule: Option<String>,
}

/// A tool call waiting for the user in a chat that holds an app somebody else
/// made, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tool_approval_request.ts"
)]
pub struct ToolApprovalRequest {
    /// The tool, as the model calls it ("web_fetch").
    pub tool: String,
    /// Its arguments, one per line.
    pub detail: String,
}

/// How a turn changed a file in the chat's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/file_change_kind.ts"
)]
pub enum FileChangeKind {
    Added,
    Modified,
    Deleted,
}

/// A file a turn changed, as the "Changed N files" list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/changed_file.ts"
)]
pub struct ChangedFile {
    /// Relative to the chat's folder, with `/`.
    pub path: String,
    pub change: FileChangeKind,
}

/// Why a turn's file changes can't be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/undo_unavailable.ts"
)]
pub enum UndoUnavailable {
    /// The folder has more files than a snapshot takes.
    TooManyFiles,
    /// The folder's files are too large to copy.
    TooLarge,
    /// The snapshot could not be read or saved.
    Failed,
}

/// Agent loop guardrails stored on `AppSettings`. Enforced by
/// `run_agent_turn` in the desktop stream manager.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/agent_guardrails.ts"
)]
pub struct AgentGuardrails {
    /// Maximum provider rounds (tool-call + continuation cycles) per user message.
    #[serde(default = "default_agent_max_steps")]
    pub max_steps: u32,
    /// Wall-clock time limit in seconds for a single agent turn. Once it has
    /// passed, no further provider round or tool step starts; a round that is
    /// still streaming is allowed to finish rather than being cut off mid-output.
    #[serde(default = "default_agent_wall_clock_secs")]
    pub wall_clock_budget_secs: u32,
    /// End the turn once every tool call in a round was a successful document
    /// creation, instead of starting another provider round only for the
    /// model to confirm what it wrote. Edits always get another round. Absent
    /// means on — settings saved before this field existed, and renderer code
    /// that builds guardrails without it, keep the default. Read it through
    /// [`AgentGuardrails::finishes_after_document_write`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub finish_after_document_write: Option<bool>,
    /// Show a system notification when a long turn finishes while Conduit is
    /// not in front. Read by the renderer only. Absent means on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notify_when_done: Option<bool>,
    /// Ids of the library agents the chat assistant may hand work to (each
    /// becomes an `ask_<id>` tool). Off by default.
    #[serde(default)]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub handoff_agents: Vec<String>,
    /// How many helpers handed work in one round may work at the same time
    /// (1 to 4), in chat and in workflows.
    #[serde(default = "default_parallel_helpers")]
    #[ts(as = "Option<u8>", optional)]
    pub parallel_helpers: u8,
}

impl AgentGuardrails {
    /// Whether a round that only wrote documents ends the turn (default on).
    pub fn finishes_after_document_write(&self) -> bool {
        self.finish_after_document_write.unwrap_or(true)
    }
}

/// A partial update to [`AgentGuardrails`]: only the fields present change, so
/// saving one setting never resets the others to their defaults.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/agent_guardrails_patch.ts"
)]
pub struct AgentGuardrailsPatch {
    #[ts(optional)]
    pub max_steps: Option<u32>,
    #[ts(optional)]
    pub wall_clock_budget_secs: Option<u32>,
    #[ts(optional)]
    pub finish_after_document_write: Option<bool>,
    #[ts(optional)]
    pub notify_when_done: Option<bool>,
    #[ts(optional)]
    pub handoff_agents: Option<Vec<String>>,
    #[ts(optional)]
    pub parallel_helpers: Option<u8>,
}

impl AgentGuardrailsPatch {
    /// The guardrails with this patch's fields applied over `base`.
    pub fn apply_to(self, base: &AgentGuardrails) -> AgentGuardrails {
        AgentGuardrails {
            max_steps: self.max_steps.unwrap_or(base.max_steps),
            wall_clock_budget_secs: self
                .wall_clock_budget_secs
                .unwrap_or(base.wall_clock_budget_secs),
            finish_after_document_write: self
                .finish_after_document_write
                .or(base.finish_after_document_write),
            notify_when_done: self.notify_when_done.or(base.notify_when_done),
            handoff_agents: self
                .handoff_agents
                .unwrap_or_else(|| base.handoff_agents.clone()),
            parallel_helpers: self.parallel_helpers.unwrap_or(base.parallel_helpers),
        }
    }
}

impl From<AgentGuardrails> for AgentGuardrailsPatch {
    fn from(full: AgentGuardrails) -> Self {
        Self {
            max_steps: Some(full.max_steps),
            wall_clock_budget_secs: Some(full.wall_clock_budget_secs),
            finish_after_document_write: full.finish_after_document_write,
            notify_when_done: full.notify_when_done,
            handoff_agents: Some(full.handoff_agents),
            parallel_helpers: Some(full.parallel_helpers),
        }
    }
}

fn default_agent_max_steps() -> u32 {
    25
}

fn default_agent_wall_clock_secs() -> u32 {
    300
}

fn default_parallel_helpers() -> u8 {
    3
}

impl Default for AgentGuardrails {
    fn default() -> Self {
        Self {
            max_steps: default_agent_max_steps(),
            wall_clock_budget_secs: default_agent_wall_clock_secs(),
            finish_after_document_write: None,
            notify_when_done: None,
            handoff_agents: Vec::new(),
            parallel_helpers: default_parallel_helpers(),
        }
    }
}

/// Persistent web search defaults, stored on `AppSettings`. Per-turn overrides
/// on `ProviderRequest.web_search` win.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/web_search_defaults.ts"
)]
pub struct WebSearchDefaults {
    /// Auto / provider-hosted / Conduit local. Defaults to Auto so existing
    /// settings files keep working without a migration.
    #[serde(default)]
    pub mode: WebSearchMode,
    /// Which local HTTP backend to use when the turn resolves to local search.
    /// Defaults to Exa (no API key needed). A saved choice is kept.
    #[serde(default)]
    pub local_backend: LocalSearchBackend,
    /// SearXNG instance base URL (`http://` or `https://`). Not a secret.
    /// Required when `local_backend` is `searxng`.
    #[serde(default)]
    #[ts(optional)]
    pub searxng_base_url: Option<String>,
    #[serde(default = "default_search_context_size")]
    pub search_context_size: SearchContextSize,
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    #[serde(default)]
    pub blocked_domains: Vec<String>,
    #[serde(default = "default_true")]
    pub external_web_access: bool,
    #[serde(default)]
    pub return_token_budget: ReturnTokenBudget,
    #[serde(default)]
    #[ts(optional)]
    pub user_location: Option<UserLocation>,
    #[serde(default)]
    pub include_sources: bool,
}

fn default_search_context_size() -> SearchContextSize {
    SearchContextSize::Medium
}

impl Default for WebSearchDefaults {
    fn default() -> Self {
        Self {
            mode: WebSearchMode::Auto,
            local_backend: LocalSearchBackend::Exa,
            searxng_base_url: None,
            search_context_size: SearchContextSize::Medium,
            allowed_domains: Vec::new(),
            blocked_domains: Vec::new(),
            external_web_access: true,
            return_token_budget: ReturnTokenBudget::Default,
            user_location: None,
            include_sources: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/provider_request.ts"
)]
pub struct ProviderRequest {
    pub request_id: String,
    pub conversation_id: String,
    pub model_id: String,
    pub messages: Vec<Message>,
    #[ts(optional)]
    pub system_prompt: Option<String>,
    #[ts(optional)]
    pub developer_prompt: Option<String>,
    #[ts(optional)]
    pub attachments: Option<Vec<String>>,
    pub tool_definitions: Vec<ToolDefinition>,
    #[ts(optional)]
    pub generation_controls: Option<GenerationControls>,
    #[ts(optional)]
    pub response_format: Option<ResponseFormatHint>,
    /// Agent web search (Phase 7). Per-turn config; the adapter decides how to
    /// serialize it onto the provider's hosted-search tool. Absent means "no
    /// web search on this turn" regardless of `AppSettings.web_search_enabled`.
    #[ts(optional)]
    pub web_search: Option<WebSearchRequest>,
    /// Continue this assistant message instead of answering a new user
    /// message: the reply the provider stopped at its output-token limit. The
    /// new text is appended to that message; no user message is added. Only
    /// the conversation's last reply, and only one that ended with `length`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub continue_message_id: Option<String>,
}

/// t0-8: a single non-streaming image-generation call. Distinct from
/// `ProviderRequest` because it is not chat-shaped — no messages, no tools,
/// no streamed deltas — and carries fields (`prompt`, `size`) a chat request
/// has no room for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenerationRequest {
    pub prompt: String,
    /// Provider-specific size hint (e.g. "1024x1024"); omitted lets the
    /// provider pick its own default.
    pub size: Option<String>,
    pub model_id: String,
}

/// Result of a `generate_image` call. Always raw bytes, never a remote URL —
/// an adapter that gets a URL back from the provider fetches it before
/// returning, so nothing downstream ever stores or renders a link that can
/// rot (t0-8).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenerationResult {
    pub bytes: Vec<u8>,
    pub mime_type: String,
}

/// t1-6 M1: a batch embedding call — one or more input strings in, one
/// vector per input out. Rust-only, deliberately **not** `#[derive(TS)]` and
/// **not** exported to `config-schema`: these never cross IPC. t0-8 already
/// learned that a `Vec<u8>`/`Vec<f32>`-shaped type generates an
/// `Array<number>` on the TypeScript side, a terrible shape for what is, in
/// practice, a few hundred to a few thousand floats per vector. Indexing and
/// retrieval both happen entirely inside the desktop crate's Rust layer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingRequest {
    pub model_id: String,
    pub inputs: Vec<String>,
}

/// Result of a `generate_embeddings` call. `vectors` is always the same
/// length as `EmbeddingRequest::inputs` and in the same order — adapters
/// enforce this via `embeddings::validate_vectors` before returning, since a
/// silently short or reordered result would corrupt whatever index it feeds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingResult {
    pub vectors: Vec<Vec<f32>>,
    pub model_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/provider_usage.ts"
)]
pub struct ProviderUsage {
    #[ts(optional)]
    pub input_tokens: Option<u64>,
    #[ts(optional)]
    pub output_tokens: Option<u64>,
    #[ts(optional)]
    pub cache_tokens: Option<u64>,
    /// Cache read (hit) tokens — separate from `cache_tokens` for cost estimation.
    #[ts(optional)]
    pub cache_read_tokens: Option<u64>,
    /// Cache write (creation) tokens — separate from `cache_tokens` for cost estimation.
    #[ts(optional)]
    pub cache_write_tokens: Option<u64>,
    #[ts(optional)]
    pub cost_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/provider_error.ts"
)]
pub struct ProviderError {
    #[ts(optional)]
    pub provider_code: Option<String>,
    pub retryable: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/provider_event.ts"
)]
pub enum ProviderEvent {
    MessageStart {
        request_id: String,
        index: usize,
    },
    ContentBlockStart {
        request_id: String,
        block_id: String,
        index: usize,
        block_kind: String,
    },
    ContentDelta {
        request_id: String,
        block_id: String,
        index: usize,
        content: String,
    },
    ReasoningDelta {
        request_id: String,
        block_id: String,
        index: usize,
        content: String,
    },
    ContentBlockStop {
        request_id: String,
        block_id: String,
        index: usize,
    },
    ToolCallStart {
        request_id: String,
        tool_call_id: String,
        index: usize,
        tool_id: String,
        name: String,
    },
    ToolCallDelta {
        request_id: String,
        tool_call_id: String,
        index: usize,
        content: String,
    },
    ToolCallComplete {
        request_id: String,
        tool_call_id: String,
        index: usize,
        #[ts(type = "Record<string, unknown>")]
        arguments: serde_json::Value,
    },
    Usage {
        request_id: String,
        usage: ProviderUsage,
    },
    Ping {
        request_id: String,
    },
    MessageComplete {
        request_id: String,
        index: usize,
        finish_reason: String,
    },
    Error {
        request_id: String,
        error: ProviderError,
    },
    // ---------------------------------------------------------------------
    // Agent web search events (Phase 7 / M-WebSearch).
    //
    // Hosted web search runs as a provider-native output item. Adapters map
    // the provider's items onto Conduit's envelope:
    //   - `web_search_call` items → ToolCallStart/Delta/Complete with
    //     tool_id="web_search" (so the renderer reuses ToolCallBlock).
    //   - `url_citation` annotations on `output_text` → Citation events
    //     bound to the originating ContentBlock.
    //   - `web_search_call.action.sources` (when `include_sources` is true)
    //     → SearchSources with the raw source list.
    //   - Per-call tool cost from the provider's usage payload → SearchCost.
    //   - When the adapter silently strips the hosted tool because the
    //     endpoint does not support it → SearchUnavailable, surfaced to the
    //     UI so it can render an explicit "not supported" state instead of
    //     silently losing search.
    // ---------------------------------------------------------------------
    SearchSources {
        request_id: String,
        index: usize,
        /// Pass-through raw sources from `web_search_call.action.sources`.
        /// The renderer shapes for display; the adapter does not parse.
        #[ts(type = "Array<Record<string, unknown>>")]
        sources: serde_json::Value,
        /// The search call these came from, when known (local `web_search`).
        /// Without it the renderer attaches sources to the latest finished
        /// search, which is wrong when a round runs several in parallel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        tool_call_id: Option<String>,
    },
    Citation {
        request_id: String,
        /// Block the citation is attached to. The renderer walks these in
        /// `start_index`/`end_index` order and inserts inline `[n]` markers.
        block_id: String,
        index: usize,
        annotation: ContentAnnotation,
    },
    SearchCost {
        request_id: String,
        index: usize,
        /// Number of web_search tool calls the model issued in this response.
        tool_calls: u32,
    },
    SearchUnavailable {
        request_id: String,
        index: usize,
        /// Why the hosted search tool was stripped or refused. Stable codes
        /// the renderer can branch on; `message` is human-readable.
        code: String,
        message: String,
    },
    // ---------------------------------------------------------------------
    // Agent loop phase events (Phase 1 — Agent Feedback & Status UI).
    //
    // These are emitted by the Rust agent loop (`run_agent_turn` in
    // stream_manager.rs) to communicate phase transitions to the frontend
    // so the UI can show progress during multi-round tool execution.
    // ---------------------------------------------------------------------
    /// Emitted when the agent loop enters a new phase or round.
    AgentPhase {
        request_id: String,
        /// Human-readable label for the current phase.
        label: String,
        /// Round number (1-based).
        round: u32,
        /// Total rounds or 0 if unknown.
        total_rounds: u32,
        /// Sub-phase identifier: "thinking", "executing_tools", "reviewing", "connecting", "finalizing"
        sub_phase: String,
    },
    /// Emitted when a tool execution starts in the agent loop.
    ToolExecutionStarted {
        request_id: String,
        tool_call_id: String,
        tool_name: String,
    },
    /// Emitted when a tool execution completes.
    ToolExecutionFinished {
        request_id: String,
        tool_call_id: String,
        tool_name: String,
        /// True if the tool execution failed.
        is_error: bool,
        /// Optional error message.
        #[ts(optional)]
        error: Option<String>,
    },
    /// Mid-turn `ask_user` form (t1-2). Answers are user-authored, not tool output.
    AskUserRequested {
        request_id: String,
        tool_call_id: String,
        title: String,
        fields: Vec<AskUserField>,
    },
    // ---------------------------------------------------------------------
    // Hand-offs in chat (`agents::handoff`). `tool_call_id` is the lead's
    // `ask_<id>` call. Adapters never produce these.
    // ---------------------------------------------------------------------
    /// An agent took on a task handed to it.
    HandoffStarted {
        request_id: String,
        tool_call_id: String,
        agent_id: String,
        name: String,
        task: String,
        /// "provider/model" it runs on.
        model: String,
        /// Its `agent_calls` row, which Stop and Redirect name; empty when
        /// it couldn't be recorded (and in logs from before it was sent).
        #[serde(default)]
        call_id: String,
        /// The request id of the helper's own turn.
        #[serde(default)]
        helper_request_id: String,
    },
    /// One of the helper's own events. A helper's helper nests another one.
    Handoff {
        request_id: String,
        tool_call_id: String,
        event: Box<ProviderEvent>,
    },
    /// The helper answered, failed or was stopped.
    HandoffFinished {
        request_id: String,
        tool_call_id: String,
        /// `done`, `failed` or `stopped`.
        status: String,
        #[ts(type = "number")]
        tokens: u64,
        #[ts(optional)]
        error: Option<String>,
        /// What it answered. Its streamed text isn't kept, so a reloaded
        /// chat shows the answer from here.
        #[ts(optional)]
        answer: Option<String>,
        /// `tokens` by kind, for its cost.
        #[serde(default)]
        usage: HandoffTokens,
    },
    /// The tokens a helper has used so far, sent after each of its rounds.
    /// Shown live only; `HandoffFinished` carries the final count.
    HandoffUsage {
        request_id: String,
        tool_call_id: String,
        #[ts(type = "number")]
        tokens: u64,
        usage: HandoffTokens,
    },
    /// The user redirected the agent whose turn this is: what they told it,
    /// kept in order among its own events so a reloaded view shows it where
    /// it was said. Only helpers' turns carry it (the chat keeps its own
    /// steering messages).
    UserNote {
        request_id: String,
        text: String,
    },
    /// The user asked the app to continue this turn's reply, which stopped at
    /// the output-token limit. The events after it extend the same reply: the
    /// turn is open again until its next terminal event, and the text picks up
    /// where the cut-off block ended. Adapters never produce it.
    ReplyContinued {
        request_id: String,
    },
    // ---------------------------------------------------------------------
    // The browser in chat (`browser::chat`). `tool_call_id` is the browser
    // tool call that is waiting. Adapters never produce these.
    // ---------------------------------------------------------------------
    /// A click, typing or choice in the chat's browser must be allowed
    /// first: the card on the tool row. Answered with `answer_browser_action`.
    BrowserApprovalRequested {
        request_id: String,
        tool_call_id: String,
        /// Boxed: it is far larger than the other events.
        request: Box<BrowserRequest>,
    },
    /// A human check or a sign-in for the person to finish in the browser
    /// window. The choices are always "Continue" and `decline`. Answered with
    /// `answer_browser_question`.
    BrowserQuestionRequested {
        request_id: String,
        tool_call_id: String,
        question: String,
        /// The question as a message code (`chat.browser.question.*`) and its
        /// values, for the UI to show in the reader's language; `question`
        /// is the English.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        code: Option<String>,
        #[serde(default)]
        #[ts(type = "Record<string, string>")]
        params: std::collections::BTreeMap<String, String>,
        /// The declining choice ("Skip this page", "Don't sign in").
        decline: String,
    },
    /// The approval or question on `tool_call_id` was answered, or resolved
    /// as declined (a steer or Stop): the UI removes it.
    BrowserPromptResolved {
        request_id: String,
        tool_call_id: String,
    },
    /// The browser call on `tool_call_id` is waiting before it opens a page
    /// on `host`: its pace, or the site asked it to slow down (`slow_down`).
    /// `seconds` is 0 when the wait is over. Not saved to the turn's log.
    BrowserPausing {
        request_id: String,
        tool_call_id: String,
        host: String,
        #[ts(type = "number")]
        seconds: u64,
        slow_down: bool,
    },
    // ---------------------------------------------------------------------
    // Commands in chat (`chat_shell`). `tool_call_id` is the `shell` call.
    // Adapters never produce these. A card is resolved with
    // `BrowserPromptResolved`, like the browser's.
    // ---------------------------------------------------------------------
    /// A command must be allowed first: the card on the tool row. Answered
    /// with `answer_command`.
    CommandApprovalRequested {
        request_id: String,
        tool_call_id: String,
        request: Box<CommandRequest>,
    },
    /// A tool that needs no approval elsewhere, in a chat that holds an app
    /// somebody else made: the card on the tool row. Answered with
    /// `answer_command`, resolved with `BrowserPromptResolved`.
    ToolApprovalRequested {
        request_id: String,
        tool_call_id: String,
        request: ToolApprovalRequest,
    },
    /// Output from the running command on `tool_call_id`, as it arrives. Not
    /// saved to the turn's log ([`ProviderEvent::CommandFinished`] is).
    CommandOutput {
        request_id: String,
        tool_call_id: String,
        text: String,
    },
    /// The command on `tool_call_id` ended. Saved, so a reloaded chat shows
    /// how it ended and the end of its output.
    CommandFinished {
        request_id: String,
        tool_call_id: String,
        exit_code: Option<i32>,
        timed_out: bool,
        sandboxed: bool,
        seconds: f64,
        /// The last part of the output (a few thousand characters).
        output_tail: String,
    },
    /// The turn changed files in the chat's folder, and they can be undone
    /// (`unavailable` says why not). Sent once, as the turn ends, and saved.
    FilesChanged {
        request_id: String,
        /// The first changed files, by path.
        files: Vec<ChangedFile>,
        /// How many files changed in all.
        total: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        unavailable: Option<UndoUnavailable>,
    },
    /// The browser call on `tool_call_id` downloaded a file the person
    /// allowed; it is saved as an attachment of the conversation.
    BrowserFileSaved {
        request_id: String,
        tool_call_id: String,
        file: SavedFile,
    },
}

/// A file a tool saved as an attachment of the conversation (a browser
/// download), as its file card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/saved_file.ts"
)]
pub struct SavedFile {
    pub attachment_id: String,
    pub name: String,
    pub mime: String,
    #[ts(type = "number")]
    pub size: u64,
}

/// Why a browser action asks rather than going ahead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/browser_ask_reason.ts"
)]
pub enum BrowserAskReason {
    /// It submits a form (always asks on a site not in the list, and for any
    /// form with a password field).
    Submit,
    /// The element's name matches the money-and-accounts word list.
    Risky,
    /// The first action on a site that isn't in the site list.
    NewSite,
    /// The chat holds an app somebody else made, so every action asks.
    ImportedApp,
    /// A page started a download (`action` is `download`).
    Download,
    /// The agent asks to use a saved sign-in (`action` is `sign_in`; the
    /// username is in `element_name`, never the password).
    SignIn,
}

/// A click, typing or choice in the agent's browser waiting for the user, as
/// the card shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/browser_request.ts"
)]
pub struct BrowserRequest {
    /// `click`, `type_text`, `choose_option`, `scroll` or `go_back`.
    pub action: String,
    pub host: String,
    pub page_url: String,
    pub page_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub element_role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub element_name: Option<String>,
    /// The text to type, in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    /// The option to choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub option: Option<String>,
    /// What the agent said it's for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub why: Option<String>,
    pub reason: BrowserAskReason,
    /// The word that made it risky, as found in the element's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub risky_word: Option<String>,
    /// What the agent read from outside before this, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub read_before: Option<String>,
    /// What was already done in the browser, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    /// (Missing when empty; the TS type says so through `?? []` at use sites.)
    #[ts(type = "Array<Record<string, unknown>>")]
    pub so_far: Vec<serde_json::Value>,
    /// The host "Always on this site" adds to the site list; `None` when it
    /// isn't offered (submits and risky words always ask).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub offer_site: Option<String>,
    /// A download's file name, as the site named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub file_name: Option<String>,
    /// A download's size in bytes, when the site said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub file_size: Option<u64>,
}

/// A helper's model tokens by kind, as the price of each is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/handoff_tokens.ts"
)]
pub struct HandoffTokens {
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cache_read_tokens: u64,
    #[ts(type = "number")]
    pub cache_write_tokens: u64,
}

impl HandoffTokens {
    /// One round's tokens, as its provider reported them.
    pub fn of(usage: &ProviderUsage) -> Self {
        Self {
            input_tokens: usage.input_tokens.unwrap_or(0),
            output_tokens: usage.output_tokens.unwrap_or(0),
            cache_read_tokens: usage.cache_read_tokens.unwrap_or(0),
            cache_write_tokens: usage.cache_write_tokens.unwrap_or(0),
        }
    }
}

impl std::ops::Add for HandoffTokens {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            input_tokens: self.input_tokens + other.input_tokens,
            output_tokens: self.output_tokens + other.output_tokens,
            cache_read_tokens: self.cache_read_tokens + other.cache_read_tokens,
            cache_write_tokens: self.cache_write_tokens + other.cache_write_tokens,
        }
    }
}

/// One field in an [`ProviderEvent::AskUserRequested`] form (max 4 per call).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/ask_user_field.ts"
)]
pub struct AskUserField {
    pub id: String,
    pub prompt: String,
    /// `"text"` or `"choice"`.
    #[serde(rename = "type")]
    pub field_type: String,
    #[ts(optional)]
    pub options: Option<Vec<String>>,
}

/// Annotations attached to a `ContentBlock`. OpenAI's `url_citation` is the
/// first variant; future annotations (file citations, container citations,
/// etc.) ride the same enum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/content_annotation.ts"
)]
pub enum ContentAnnotation {
    #[serde(rename_all = "camelCase")]
    UrlCitation {
        url: String,
        title: String,
        #[serde(rename = "startIndex")]
        start_index: u32,
        #[serde(rename = "endIndex")]
        end_index: u32,
    },
}

// =============================================================================
// Tool Types
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/permission_level.ts"
)]
pub enum PermissionLevel {
    ReadOnly,
    SideEffectful,
    Sensitive,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tool_kind.ts"
)]
pub enum ToolKind {
    /// JSON-schema function tool. Serialized as
    /// `{"type":"function","function":{...}}`. Default for `ToolDefinition`s
    /// without an explicit `kind`.
    Function,
    /// Provider-defined hosted tool. Identified by `tool_id`; the adapter
    /// owns the wire shape. Used for OpenAI's `web_search`, `code_interpreter`,
    /// `file_search`, etc. `host_config` carries provider-agnostic knobs.
    Hosted,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tool_definition.ts"
)]
pub struct ToolDefinition {
    pub tool_id: String,
    pub name: String,
    pub description: String,
    #[ts(type = "Record<string, unknown>")]
    pub input_schema: serde_json::Value,
    /// Discriminates function tools from hosted (provider-defined) tools.
    /// Defaults to `Function` on deserialize when absent.
    #[ts(optional)]
    pub kind: Option<ToolKind>,
    /// Hosted-tool options (only meaningful when `kind = Hosted`). Provider-
    /// agnostic JSON blob; the adapter interprets it.
    #[ts(optional, type = "Record<string, unknown>")]
    pub host_config: Option<serde_json::Value>,
    #[ts(optional)]
    pub permission_level: Option<PermissionLevel>,
    #[ts(optional)]
    pub display_group: Option<String>,
    #[ts(optional)]
    pub tenant_scope: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tool_call_status.ts"
)]
pub enum ToolCallStatus {
    Pending,
    Approved,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tool_call_record.ts"
)]
pub struct ToolCallRecord {
    pub id: String,
    pub tool_id: String,
    pub request_id: String,
    pub status: ToolCallStatus,
    #[ts(optional, type = "Record<string, unknown>")]
    pub arguments: Option<serde_json::Value>,
    #[ts(optional, type = "unknown")]
    pub result: Option<serde_json::Value>,
    #[ts(optional)]
    pub error: Option<String>,
    #[ts(optional)]
    pub approved_at: Option<String>,
    #[ts(optional)]
    pub completed_at: Option<String>,
}

// =============================================================================
// Artifact Types
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/artifact_kind.ts"
)]
pub enum ArtifactKind {
    Markdown,
    Text,
    Code,
    Json,
    Html,
    Image,
    /// A workbook spec (`ArtifactContent::Json`) that the app computes and
    /// writes as .xlsx; see `src-tauri/src/sheets`.
    Spreadsheet,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/artifact.ts"
)]
pub struct Artifact {
    pub id: String,
    pub conversation_id: String,
    pub kind: ArtifactKind,
    #[ts(optional)]
    pub title: Option<String>,
    #[ts(optional)]
    pub source_message_id: Option<String>,
    #[ts(optional)]
    pub cloud_share_id: Option<String>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub metadata: Option<serde_json::Value>,
    pub created_at: String,
    #[ts(optional)]
    pub updated_at: Option<String>,
    #[ts(optional)]
    pub mime_type: Option<String>,
    #[ts(optional)]
    pub content_text: Option<String>,
    #[ts(optional, type = "unknown")]
    pub content_json: Option<serde_json::Value>,
    #[ts(optional)]
    pub content_path: Option<String>,
    #[ts(optional)]
    pub content_hash: Option<String>,
    #[ts(optional)]
    pub size_bytes: Option<i64>,
}

// =============================================================================
// App Types (mini-apps: a saved snapshot of an HTML artifact)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_category.ts"
)]
pub enum AppCategory {
    Tools,
    LiveData,
    Learn,
    Play,
    Writing,
    Other,
}

impl AppCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tools => "tools",
            Self::LiveData => "live-data",
            Self::Learn => "learn",
            Self::Play => "play",
            Self::Writing => "writing",
            Self::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "tools" => Self::Tools,
            "live-data" => Self::LiveData,
            "learn" => Self::Learn,
            "play" => Self::Play,
            "writing" => Self::Writing,
            "other" => Self::Other,
            _ => return None,
        })
    }
}

/// Where an app came from: a page in a chat, Conduit itself, or a
/// `.conduitapp` file somebody else made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_origin.ts"
)]
pub enum AppOrigin {
    Saved,
    Starter,
    Imported,
}

impl AppOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Starter => "starter",
            Self::Imported => "imported",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "saved" => Self::Saved,
            "starter" => Self::Starter,
            "imported" => Self::Imported,
            _ => return None,
        })
    }
}

/// The https origins an app says it talks to. Declaring a host is not a
/// grant: ADR-010's first-use prompt still decides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_network.ts"
)]
pub struct AppNetwork {
    pub hosts: Vec<String>,
}

/// A page's `window.conduit.storage` allowance (ADR-012). Declaring `storage`
/// in a `<meta name="conduit-capability">` tag gets an app this, fixed at
/// 5 MiB; the same cap the bridge enforces in Rust for every principal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_storage.ts"
)]
pub struct AppStorage {
    pub quota_bytes: u64,
}

/// A page's model-access allowance (ADR-014). Declaring `llm` in a
/// `<meta name="conduit-capability">` tag lets the page ask
/// `window.conduit.llm.complete()`, once the user grants it — a one-shot,
/// text-in-text-out completion with no tools, memory or conversation history.
/// No fields today: the struct exists so a later per-app model choice or
/// token budget (ADR-014's "Consequences") has somewhere to land without
/// another manifest version bump.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_llm.ts"
)]
pub struct AppLlm {}

/// What an app may ask for. Unknown keys are rejected, not ignored, so a
/// manifest can't smuggle in a capability this version doesn't understand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_capabilities.ts"
)]
pub struct AppCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub network: Option<AppNetwork>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub storage: Option<AppStorage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub llm: Option<AppLlm>,
    /// Operating-system abilities the page declared (installable apps
    /// phase 3). Each is asked for on first use in the app's own window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub os: Option<Vec<OsCapability>>,
}

/// An operating-system ability an app may ask for, in its own window only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/os_capability.ts"
)]
pub enum OsCapability {
    /// Show system notifications.
    Notify,
    /// Register global keyboard shortcuts.
    Shortcut,
    /// Keep its window above other windows.
    Float,
    /// Show a tray icon and keep running when its window closes.
    Tray,
}

/// Where one OS ability stands for an app's current version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/os_permission.ts"
)]
pub enum OsPermission {
    Allowed,
    Denied,
    /// Not decided for this version: the app's first use asks.
    Ask,
}

/// An app's OS abilities as its window shows them: each declared one and
/// where it stands. Undeclared abilities are absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_os_state.ts"
)]
pub struct AppOsState {
    pub permissions: Vec<AppOsPermissionState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_os_permission_state.ts"
)]
pub struct AppOsPermissionState {
    pub capability: OsCapability,
    pub permission: OsPermission,
    /// Whether it is in effect right now (a shortcut registered, a tray icon
    /// shown, the window kept on top). Notifications are never "active".
    pub active: bool,
}

impl OsCapability {
    pub const ALL: [OsCapability; 4] = [Self::Notify, Self::Shortcut, Self::Float, Self::Tray];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Notify => "notify",
            Self::Shortcut => "shortcut",
            Self::Float => "float",
            Self::Tray => "tray",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == raw)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_created_with.ts"
)]
pub struct AppCreatedWith {
    pub conduit: String,
    pub from_artifact: bool,
}

/// A page's launch input declaration (ADR-013): a city, units, a currency
/// pair — a value Conduit asks for in a form it draws itself, stores per app,
/// and hands to the page as `window.conduit.inputs`.
///
/// Unknown fields are rejected, not ignored, so a declaration can't smuggle in
/// a shape this version doesn't understand. `default` and `options` are
/// `serde_json::Value`/`Vec<String>` rather than typed per-kind, matching
/// `AppInput`'s own kind switch: `provider_core::app_inputs` is what actually
/// checks a value fits its declared kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_input.ts"
)]
pub struct AppInput {
    /// 1-40 characters: letters, digits, `-` and `_`.
    pub id: String,
    /// 1-60 characters, non-empty once trimmed.
    pub label: String,
    #[serde(rename = "type")]
    pub kind: AppInputKind,
    #[serde(default)]
    pub required: bool,
    /// Must be a valid value of this input when present (`app_inputs::validate_value`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub default: Option<serde_json::Value>,
    /// `enum` only: 1-50 options, each 1-60 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub options: Option<Vec<String>>,
    /// What the form shows in other interface languages, keyed by language
    /// tag (`de`, `pt-BR`). Display only: values stay `options` entries and
    /// `label` is the fallback. At most 16 tags (`app_inputs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub translations: Option<std::collections::BTreeMap<String, AppInputTranslation>>,
}

/// One language's display text for an [`AppInput`]: its label, and names for
/// any of an `enum` input's options (keyed by the option value). Either may be
/// left out, and an untranslated option shows its value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_input_translation.ts"
)]
pub struct AppInputTranslation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub options: Option<std::collections::BTreeMap<String, String>>,
}

/// The type of one [`AppInput`]. There is deliberately no secret type —
/// credentials are a Rust concern per host, not something a page's own launch
/// form collects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_input_kind.ts"
)]
pub enum AppInputKind {
    /// At most 500 characters.
    String,
    /// A finite number.
    Number,
    Boolean,
    /// One of the input's declared `options`.
    Enum,
    /// `YYYY-MM-DD`, a real calendar date.
    Date,
}

/// An app's manifest: stored with the app, and the `manifest.json` of a
/// `.conduitapp` file once export exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_manifest.ts"
)]
pub struct AppManifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon: Option<String>,
    pub category: AppCategory,
    pub version: String,
    #[serde(default)]
    pub capabilities: AppCapabilities,
    pub created_with: AppCreatedWith,
    /// Launch inputs the page declares (ADR-013).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<AppInput>,
}

/// One app in the Apps list.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_summary.ts"
)]
pub struct AppSummary {
    pub id: String,
    pub name: String,
    #[ts(optional)]
    pub description: Option<String>,
    #[ts(optional)]
    pub icon: Option<String>,
    pub category: AppCategory,
    pub version: String,
    pub origin: AppOrigin,
    /// Declared hosts, from the manifest.
    pub hosts: Vec<String>,
    /// Whether the manifest declares `storage` (ADR-012).
    pub storage: bool,
    /// Whether the manifest declares `llm` (ADR-014).
    pub llm: bool,
    #[ts(optional)]
    pub source_artifact_id: Option<String>,
    /// The source artifact still exists and its content differs from this
    /// app's snapshot.
    pub source_changed: bool,
    /// The version an update from the chat's page replaced, which Revert
    /// brings back. `None` until the first update.
    #[ts(optional)]
    pub previous_version: Option<String>,
    /// The starter app this is a copy of, for apps added from Starter apps.
    #[ts(optional)]
    pub starter_id: Option<String>,
    /// Where an imported app came from; absent for the user's own.
    #[ts(optional)]
    pub provenance: Option<AppProvenance>,
    #[ts(optional)]
    pub last_opened_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Launch inputs the app declares, from the manifest (ADR-013).
    pub inputs: Vec<AppInput>,
    /// A required input has no stored value and no default: the app view
    /// opens the Inputs form on first open instead of the page.
    pub inputs_missing: bool,
}

/// Where an installed app shows up on this computer: the Start menu
/// (Windows), the Applications folder (macOS) or the app menu (Linux).
/// `Unsupported` where Conduit can't install apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_install_place.ts"
)]
pub enum AppInstallPlace {
    StartMenu,
    Applications,
    AppMenu,
    Unsupported,
}

/// Whether an app is installed on this computer (its own Start menu,
/// Applications or app-menu entry that opens it in its own window).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_install_status.ts"
)]
pub struct AppInstallStatus {
    pub app_id: String,
    pub installed: bool,
    /// A desktop shortcut was added too (Windows and Linux).
    pub desktop_shortcut: bool,
    pub place: AppInstallPlace,
}

/// One size of an installed app's icon, drawn by the page (it has the
/// fonts the tile uses, colour emoji included). Base64 PNG, square.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_icon_image.ts"
)]
pub struct AppIconImage {
    pub size: u32,
    pub png_base64: String,
}

/// A ready-made app bundled with Conduit, as the Apps page lists it. Its
/// name and description are the matching Ideas strings (`idea_id`).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/starter_app_info.ts"
)]
pub struct StarterAppInfo {
    pub id: String,
    pub idea_id: String,
    pub category: AppCategory,
    pub icon: String,
    pub hosts: Vec<String>,
    /// The user's copy, once added.
    #[ts(optional)]
    pub installed_app_id: Option<String>,
}

// =============================================================================
// Slides
// =============================================================================

/// Where a deck is in its life: the storyline is still being agreed, or the
/// slides are being built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/deck_stage.ts"
)]
pub enum DeckStage {
    Storyline,
    Slides,
}

impl DeckStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Storyline => "storyline",
            Self::Slides => "slides",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "storyline" => Some(Self::Storyline),
            "slides" => Some(Self::Slides),
            _ => None,
        }
    }
}

/// Why a deck snapshot was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/deck_snapshot_cause.ts"
)]
pub enum DeckSnapshotCause {
    Created,
    AiTurn,
    Manual,
    Restore,
}

impl DeckSnapshotCause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::AiTurn => "ai-turn",
            Self::Manual => "manual",
            Self::Restore => "restore",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "created" => Some(Self::Created),
            "ai-turn" => Some(Self::AiTurn),
            "manual" => Some(Self::Manual),
            "restore" => Some(Self::Restore),
            _ => None,
        }
    }
}

/// One line of a deck's storyline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/storyline_item.ts"
)]
pub struct StorylineItem {
    pub id: String,
    pub text: String,
}

/// A saved Slides theme: one the user or the model made, kept in the theme
/// library so it can be picked again. The built-in themes are not listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/slide_theme.ts"
)]
pub struct SlideTheme {
    pub name: String,
    pub css: String,
    pub updated_at: String,
}

/// One text slot of a slide: an element with `data-text`. `index` is its
/// 0-based position among the slide's slots, `html` its inner HTML and `text`
/// the visible text. A pinned slot carries `data-owner="user"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/slide_slot.ts"
)]
pub struct SlideSlot {
    pub index: u32,
    pub name: String,
    pub html: String,
    pub text: String,
    pub pinned: bool,
    /// The slot element's lowercase tag name (`h1`, `li`, `b`, ...).
    pub tag: String,
    /// The slot element's class list.
    pub classes: Vec<String>,
}

/// One slide of a deck. `html` is the slide's inner HTML; `slots` are computed
/// from it on every read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/deck_slide.ts"
)]
pub struct DeckSlide {
    pub id: String,
    pub position: u32,
    pub layout: String,
    pub html: String,
    pub notes: String,
    #[serde(default)]
    pub slots: Vec<SlideSlot>,
}

/// A user edit of one slot, addressed by `(index, name)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/slot_edit.ts"
)]
pub struct SlotEdit {
    pub index: u32,
    pub name: String,
    pub html: String,
}

/// Matches of a find-and-replace on one slide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/slide_replace_count.ts"
)]
pub struct SlideReplaceCount {
    pub slide_id: String,
    pub position: u32,
    pub count: u32,
    pub notes_count: u32,
}

/// The outcome (or dry-run preview) of a deck-wide find-and-replace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/deck_replace_result.ts"
)]
pub struct DeckReplaceResult {
    pub total: u32,
    pub applied: bool,
    pub slides: Vec<SlideReplaceCount>,
}

/// One deck in the Slides list.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/deck_summary.ts"
)]
pub struct DeckSummary {
    pub id: String,
    pub title: String,
    pub theme_name: String,
    pub slide_count: u32,
    pub stage: DeckStage,
    #[ts(optional)]
    pub conversation_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[ts(optional)]
    pub last_opened_at: Option<String>,
}

/// A deck with its theme, storyline and slides, for the workspace.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/deck_detail.ts"
)]
pub struct DeckDetail {
    pub id: String,
    pub title: String,
    pub theme_name: String,
    pub theme_css: String,
    pub stage: DeckStage,
    pub storyline: Vec<StorylineItem>,
    pub slides: Vec<DeckSlide>,
    #[ts(optional)]
    pub conversation_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// What the model assumed about audience, goal and length (empty when none).
    pub assumptions: String,
}

/// One entry in a deck's history list.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/deck_snapshot_summary.ts"
)]
pub struct DeckSnapshotSummary {
    pub id: String,
    pub cause: DeckSnapshotCause,
    pub label: String,
    pub slide_count: u32,
    pub created_at: String,
}

// =============================================================================
// Writing
// =============================================================================

/// Where a draft is in its life: the outline is still being agreed, or the
/// draft is being written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_stage.ts"
)]
pub enum DraftStage {
    Outline,
    Draft,
}

impl DraftStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Outline => "outline",
            Self::Draft => "draft",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "outline" => Some(Self::Outline),
            "draft" => Some(Self::Draft),
            _ => None,
        }
    }
}

/// Who wrote a block of a draft: the model, the user, or the model and then
/// the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/block_owner.ts"
)]
pub enum BlockOwner {
    Ai,
    User,
    Mixed,
}

/// One planned section of a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/outline_section.ts"
)]
pub struct OutlineSection {
    pub heading: String,
    pub intent: String,
    #[serde(default)]
    #[ts(optional)]
    pub target_words: Option<u32>,
}

/// One top-level block of a draft's Markdown (a heading, paragraph, list,
/// quote, code block, table or other), with its stable id and who owns it.
/// `start`/`end` are UTF-16 code-unit offsets into the draft's `markdown`;
/// the text between blocks (blank lines) belongs to no block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_block.ts"
)]
pub struct DraftBlock {
    pub id: String,
    /// `heading` | `paragraph` | `list` | `quote` | `code` | `table` | `other`.
    pub kind: String,
    pub owner: BlockOwner,
    /// The user wrote or changed it; the model keeps it word for word.
    pub pinned: bool,
    pub start: u32,
    pub end: u32,
}

/// One draft in the Writing list.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_summary.ts"
)]
pub struct DraftSummary {
    pub id: String,
    pub title: String,
    pub stage: DraftStage,
    pub words: u32,
    pub updated_at: String,
}

/// A draft with its outline, Markdown and blocks, for the studio.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_detail.ts"
)]
pub struct DraftDetail {
    pub id: String,
    pub title: String,
    pub conversation_id: String,
    pub stage: DraftStage,
    pub brief: String,
    pub outline: Vec<OutlineSection>,
    pub markdown: String,
    pub blocks: Vec<DraftBlock>,
    pub words: u32,
    pub created_at: String,
    pub updated_at: String,
    /// What the model may draw on while writing this draft.
    pub sources: DraftSources,
}

/// A draft's sources beyond the user's document collections (those are the
/// draft chat's own collections): local web search in its turns, and the
/// Research reports whose verified facts it writes from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_sources.ts"
)]
pub struct DraftSources {
    #[serde(default)]
    pub web_search: bool,
    #[serde(default)]
    pub research_run_ids: Vec<String>,
}

/// A finished Research run a draft can be written from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_report_summary.ts"
)]
pub struct ResearchReportSummary {
    pub run_id: String,
    pub question: String,
    #[ts(optional)]
    pub finished_at: Option<String>,
    /// Sources the report cites.
    pub cited_sources: u32,
    /// Verified claims.
    pub claims: u32,
}

/// The verified facts of one Research run attached to a draft, numbered for
/// citing (`R<n>.<m>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_material.ts"
)]
pub struct ResearchMaterial {
    pub run_id: String,
    pub question: String,
    pub claims: Vec<ResearchMaterialClaim>,
    /// Some verified claims were left out to stay within the caps.
    pub truncated: bool,
}

/// One verified claim with the page it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_material_claim.ts"
)]
pub struct ResearchMaterialClaim {
    /// `R<n>.<m>`: report n (in the draft's order), claim m.
    pub id: String,
    pub claim: String,
    #[ts(optional)]
    pub source_title: Option<String>,
    pub url: String,
}

/// Why a draft snapshot was taken. Kebab-case on the wire, like
/// `DeckSnapshotCause` and the stored value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_snapshot_cause.ts"
)]
pub enum DraftSnapshotCause {
    Created,
    AiTurn,
    Manual,
    Restore,
}

impl DraftSnapshotCause {
    /// The stored value (`'ai-turn'` like deck snapshots).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::AiTurn => "ai-turn",
            Self::Manual => "manual",
            Self::Restore => "restore",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "created" => Some(Self::Created),
            "ai-turn" => Some(Self::AiTurn),
            "manual" => Some(Self::Manual),
            "restore" => Some(Self::Restore),
            _ => None,
        }
    }
}

/// One entry in a draft's history list.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_snapshot_summary.ts"
)]
pub struct DraftSnapshotSummary {
    pub id: String,
    pub cause: DraftSnapshotCause,
    #[ts(optional)]
    pub label: Option<String>,
    pub words: u32,
    pub created_at: String,
}

/// The file format a draft is exported as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/draft_export_format.ts"
)]
pub enum DraftExportFormat {
    Markdown,
    Html,
    Docx,
}

/// An app with its page, for opening it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_detail.ts"
)]
pub struct AppDetail {
    #[serde(flatten)]
    #[ts(flatten)]
    pub summary: AppSummary,
    pub html: String,
}

/// Where an imported app came from. Said by the file, not checked by anyone,
/// except `package_hash`, which Conduit works out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_provenance.ts"
)]
pub struct AppProvenance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub license: Option<String>,
    /// sha256 of the whole `.conduitapp` file, hex.
    pub package_hash: String,
    pub installed_at: String,
    /// Set for an app from the gallery: the version it was added at or last
    /// updated to. This one is checked, by the gallery's signature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub gallery: Option<AppGallerySource>,
    /// The gallery version Revert goes back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous_gallery: Option<AppGallerySource>,
}

/// A gallery app at one version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_gallery_source.ts"
)]
pub struct AppGallerySource {
    pub slug: String,
    pub version: String,
    /// sha256 of that version's page, hex. The app's own page differs once the
    /// user changes it.
    pub page_hash: String,
}

/// A site a shared app may contact, with the reason it gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_package_site.ts"
)]
pub struct AppPackageSite {
    /// `https://host[:port]`.
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
}

/// An ability a shared app may ask for (`storage`, `llm`, `notify`, ...),
/// with the reason it gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_package_ability.ts"
)]
pub struct AppPackageAbility {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
}

/// What the install screen shows about a `.conduitapp` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_package_preview.ts"
)]
pub struct AppPackagePreview {
    /// Names the package Conduit is holding, for `install_app_package`: what
    /// is installed is what was shown, even if the file changes meanwhile.
    pub token: String,
    pub name: String,
    #[ts(optional)]
    pub description: Option<String>,
    #[ts(optional)]
    pub icon: Option<String>,
    pub category: AppCategory,
    pub version: String,
    #[ts(optional)]
    pub author: Option<String>,
    #[ts(optional)]
    pub license: Option<String>,
    pub sites: Vec<AppPackageSite>,
    pub abilities: Vec<AppPackageAbility>,
    /// Sites found in the page's code that it doesn't declare. Refused.
    pub undeclared_sites: Vec<String>,
    /// From the gallery, so reviewed; otherwise from a file.
    pub from_gallery: bool,
    /// Set when this is a newer version of an app the user has.
    #[ts(optional)]
    pub update: Option<AppPackageUpdate>,
    /// The page's source, for "View source".
    pub html: String,
}

/// How a gallery app's new version differs from the user's copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_package_update.ts"
)]
pub struct AppPackageUpdate {
    pub app_id: String,
    pub from_version: String,
    /// The user changed their copy, so it isn't replaced: the new version can
    /// only be added next to it.
    pub changed: bool,
    pub new_sites: Vec<String>,
    pub new_abilities: Vec<String>,
    /// What the version changed, as its gallery entry says.
    #[ts(optional)]
    pub changes: Option<String>,
}

/// An app in the gallery, and the user's copy of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/gallery_app.ts"
)]
pub struct GalleryApp {
    pub slug: String,
    pub name: String,
    #[ts(optional)]
    pub description: Option<String>,
    #[ts(optional)]
    pub icon: Option<String>,
    pub category: AppCategory,
    pub version: String,
    #[ts(optional)]
    pub author: Option<String>,
    pub hosts: Vec<String>,
    /// The user's copy, if they added it.
    #[ts(optional)]
    pub app_id: Option<String>,
    /// The gallery has a newer version than that copy.
    pub update_available: bool,
}

/// What the Share app dialog shows before a file is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_share_check.ts"
)]
pub struct AppShareCheck {
    pub sites: Vec<AppPackageSite>,
    pub abilities: Vec<AppPackageAbility>,
    /// Sites in the page's code the file won't be allowed to reach.
    pub undeclared_sites: Vec<String>,
    /// The app was given every site or full web access here; a shared copy
    /// never gets that.
    pub broad_access: bool,
    /// Text in the page that looks like a key or token, shortened.
    pub secrets: Vec<String>,
    /// Text in the page that looks personal: an email address, the home
    /// folder or the account name.
    pub personal: Vec<String>,
    /// From the file this app came from, if it was itself imported.
    #[ts(optional)]
    pub author: Option<String>,
    #[ts(optional)]
    pub license: Option<String>,
}

/// Where to change an app: the chat and the page it is linked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_change_target.ts"
)]
pub struct AppChangeTarget {
    pub conversation_id: String,
    pub artifact_id: String,
    /// The chat was started just now with the app's page, because the page
    /// it was saved from is gone (or it never had one).
    pub created: bool,
}

/// How much of a principal's `window.conduit.storage` is in use (ADR-012).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/page_storage_usage.ts"
)]
pub struct PageStorageUsage {
    pub bytes: u64,
    pub keys: u64,
}

// =============================================================================
// Page model access (ADR-014)
// =============================================================================
//
// `window.conduit.llm.complete()`: a page's one-shot, text-in-text-out
// completion through the user's active provider. No tools, no memory, no
// conversation history, and the call is never written into any conversation
// (see `page_llm` in the desktop crate).

/// How a page (or app) was allowed to use the model: for this run of the app
/// only, or remembered for next time. Mirrors `principal_grants`'s two levels
/// for other capabilities (compare `net`'s "Allow this time" / "Always allow").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/page_llm_grant.ts"
)]
pub enum PageLlmGrant {
    Always,
    Session,
}

/// What a page sees before it calls `window.conduit.llm.complete()`: which
/// provider would answer, whether it's local, why it can't answer right now
/// (if it can't), and whether the user has already allowed this page to use
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/page_llm_state.ts"
)]
pub struct PageLlmState {
    pub provider_id: String,
    pub provider_name: String,
    pub is_local: bool,
    /// Why the page cannot use the model right now (local-only mode with a
    /// cloud provider active, or no provider configured); `None` when it can.
    pub blocked_reason: Option<String>,
    pub granted: Option<PageLlmGrant>,
}

/// A page's request to `page_llm_complete`. `prompt` is the only required
/// field; everything else has a default enforced in Rust, not just here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/page_llm_request.ts"
)]
pub struct PageLlmRequest {
    pub prompt: String,
    /// Fenced into the fixed preamble as `<page-instructions>`; never treated
    /// as coming from the user or from Conduit.
    #[ts(optional)]
    pub system: Option<String>,
    /// 1..=2048; defaults to 1024.
    #[ts(optional)]
    pub max_tokens: Option<u32>,
    /// Asks the model to reply with only a JSON value. Conduit does not parse
    /// or validate the reply — the page still gets `{ text }` and parses it
    /// itself.
    #[ts(optional)]
    pub json: Option<bool>,
    /// Which of an app's model mappings answers; defaults to `default`.
    /// Ignored for pages in a chat, which always use the active model.
    #[serde(default)]
    #[ts(optional)]
    pub slot: Option<AppLlmSlot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/page_llm_reply.ts"
)]
pub struct PageLlmReply {
    pub text: String,
}

// =============================================================================
// App settings (per-app model slots, daily cap, activity)
// =============================================================================

/// Which of an app's two model mappings a page call uses. `quick` is for
/// short, cheap calls; unset, it follows `default`, which follows the
/// active model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_llm_slot.ts"
)]
pub enum AppLlmSlot {
    Default,
    Quick,
}

/// A specific provider and model an app's slot is mapped to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_model_choice.ts"
)]
pub struct AppModelChoice {
    pub provider_id: String,
    pub model: String,
}

/// An app's slot mappings; `None` follows the fallback (see [`AppLlmSlot`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_model_slots.ts"
)]
pub struct AppModelSlots {
    pub default: Option<AppModelChoice>,
    pub quick: Option<AppModelChoice>,
}

/// One local day of an app's model use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_usage_day.ts"
)]
pub struct AppUsageDay {
    /// `YYYY-MM-DD`, local time.
    pub day: String,
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    pub calls: u32,
}

/// What the app settings page shows about models and usage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_settings_view.ts"
)]
pub struct AppSettingsView {
    pub slots: AppModelSlots,
    /// The user's own daily limit for cloud models; `None` uses the default.
    #[ts(type = "number | null")]
    pub daily_token_cap: Option<u64>,
    #[ts(type = "number")]
    pub default_daily_token_cap: u64,
    /// Cloud-model tokens used today (local day), which count against the limit.
    #[ts(type = "number")]
    pub cloud_tokens_today: u64,
    /// The last 7 local days, oldest first, days without use included.
    pub usage: Vec<AppUsageDay>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_activity_kind.ts"
)]
pub enum AppActivityKind {
    Model,
    Fetch,
    Storage,
}

/// One line of an app's activity log. Never carries prompts, replies, URL
/// paths or stored values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_activity_entry.ts"
)]
pub struct AppActivityEntry {
    /// RFC 3339. For a storage line, the day's latest write.
    pub at: String,
    pub kind: AppActivityKind,
    pub ok: bool,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    #[ts(type = "number | null")]
    pub input_tokens: Option<u64>,
    #[ts(type = "number | null")]
    pub output_tokens: Option<u64>,
    /// The origin, e.g. `https://api.open-meteo.com`.
    pub host: Option<String>,
    pub method: Option<String>,
    pub status: Option<u16>,
    /// A bridge error code (`quota`, `not_granted`, …), never a message.
    pub error: Option<String>,
    /// 1, or the number of storage writes that day.
    pub count: u32,
}

/// One stored key of a page or app, for the data viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/page_storage_entry.ts"
)]
pub struct PageStorageEntry {
    pub key: String,
    #[ts(type = "number")]
    pub bytes: u64,
    pub updated_at: String,
}

/// A provider a page or app has been allowed to send prompts to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/page_llm_provider_grant.ts"
)]
pub struct PageLlmProviderGrant {
    pub provider_id: String,
    pub provider_name: String,
    pub is_local: bool,
    pub created_at: String,
}

// =============================================================================
// Attachment Types
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/retention_state.ts"
)]
pub enum RetentionState {
    Active,
    Deleted,
    Redacted,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/attachment.ts"
)]
pub struct Attachment {
    pub id: String,
    pub conversation_id: String,
    pub path: String,
    pub mime_type: String,
    pub size_bytes: u64,
    #[ts(optional)]
    pub hash: Option<String>,
    #[ts(optional)]
    pub origin: Option<String>,
    #[ts(optional)]
    pub retention_state: Option<RetentionState>,
    pub created_at: String,
}

// =============================================================================
// Tenant and Connector Types
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tenant_identity.ts"
)]
pub struct TenantIdentity {
    pub app_name: String,
    pub display_name: String,
    #[ts(optional)]
    pub accent_color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/model_policy.ts"
)]
pub struct ModelPolicy {
    pub default_model_id: String,
    pub allowed_model_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/tenant_config.ts"
)]
pub struct TenantConfig {
    pub id: String,
    pub version: String,
    pub identity: TenantIdentity,
    pub model_policy: ModelPolicy,
    pub feature_flags: Vec<String>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub connector_policy: Option<serde_json::Value>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub license_policy: Option<serde_json::Value>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub audit_policy: Option<serde_json::Value>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub cloud_policy: Option<serde_json::Value>,
}

// =============================================================================
// Brand / White-Label Types
// =============================================================================
//
// `docs/architecture/foundation-contracts.md` states the constraint these
// types exist to satisfy: "Runtime branding is a config problem, not a code
// fork." Branding is therefore *data*, validated against this schema, and
// never a stylesheet or a code path.
//
// These deliberately superset `TenantIdentity` above rather than replacing it.
// `TenantConfig` is fetched from the cloud and cached in `tenant_config_cache`;
// a `BrandConfig` is authored locally by the user. Both describe the same
// thing, so both converge on one apply path — see `From<TenantIdentity>`.
//
// Two consumers read a `BrandConfig`: the renderer applies it at runtime via
// `setProperty` over an allowlist, and (later) a build-time emitter bakes it
// into a packaged rebrand. The curated key set below is what keeps those two
// honest with each other.

/// Colours a brand may set, one theme's worth.
///
/// Eighteen keys, not the ~124 in `tokens.css`. The rest are either structural
/// (spacing, radii, type scale — not brand) or derived: `--hue-a08/12/20/40`
/// are already `color-mix()` over `--hue` in tokens.css, so setting the accent
/// carries its own tints for free, and `--hue-weak` derives the same way.
///
/// A format with 124 authorable keys is one nobody — human or LLM — fills in
/// correctly, and every key left unset is a contrast bug.
///
/// Values are hex only (`#rgb`, `#rrggbb`, `#rrggbbaa`), enforced by the
/// validator rather than the type. That grammar is deliberately narrower than
/// CSS: it means a brand file cannot express `url(...)` and so cannot reach the
/// network, whatever the CSP happens to allow.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_palette.ts"
)]
pub struct BrandPalette {
    /// `--bg` — the app ground.
    pub bg: String,
    /// `--bg-side` — sidebar/rail ground.
    pub bg_side: String,
    /// `--card` — raised surface (messages, panels).
    pub card: String,
    /// `--card-hi` — hovered/active card.
    pub card_hi: String,
    /// `--line` — default border.
    pub line: String,
    /// `--line-soft` — subdued divider.
    pub line_soft: String,
    /// `--line-hi` — emphasised border.
    pub line_hi: String,
    /// `--ink` — primary text. Contrast-checked against every surface.
    pub ink: String,
    /// `--ink-2` — secondary text.
    pub ink2: String,
    /// `--ink-3` — tertiary text.
    pub ink3: String,
    /// `--hue` — the accent. `--hue-a08/12/20/40` and `--hue-weak` derive from
    /// this in CSS; do not add them here.
    pub hue: String,
    /// `--hue-text` — accent tuned for text-on-background contrast.
    pub hue_text: String,
    /// `--hue-solid` — accent as a solid fill.
    pub hue_solid: String,
    /// `--on-hue` — text drawn on top of `hue_solid`.
    pub on_hue: String,
    /// `--ok` — success.
    pub ok: String,
    /// `--warn` — warning.
    pub warn: String,
    /// `--err` — error.
    pub err: String,
    /// `--link` — hyperlink.
    pub link: String,
}

/// Both themes. Neither is optional.
///
/// `tokens.css:413-418` documents the specificity trap that makes this
/// mandatory: a palette that overrides colours for dark but not light leaves
/// the light-mode rules winning on some tokens and losing on others, which
/// silently produces unreadable text rather than an obvious failure. The
/// validator rejects a half-specified palette for that reason.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_themes.ts"
)]
pub struct BrandThemes {
    pub dark: BrandPalette,
    pub light: BrandPalette,
}

/// A user-supplied logo, resolved relative to the brand directory.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_logo.ts"
)]
pub struct BrandLogo {
    /// Filename only, never a path or a URL. The loader joins it to the brand
    /// directory itself so a config cannot reach outside that directory.
    pub file: String,
}

/// Product naming. The local counterpart of [`TenantIdentity`].
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_identity.ts"
)]
pub struct BrandIdentity {
    /// Short name used inline in prose: "Restart Northwind".
    pub app_name: String,
    /// Full name for headings. Often identical to `app_name`.
    pub display_name: String,
    /// Composer placeholder. Defaults to `Message <app_name>…` when absent.
    #[ts(optional)]
    pub tagline: Option<String>,
}

impl From<TenantIdentity> for BrandIdentity {
    /// Cloud-issued identity into local brand identity.
    ///
    /// This is the convergence point promised above: when the tenant-config
    /// fetch lands it produces a `TenantIdentity`, and it must drive the same
    /// apply path a local `brand.md` does rather than a second one.
    ///
    /// `accent_color` is deliberately dropped here — it is a single colour,
    /// while a [`BrandPalette`] needs eighteen across two themes. Deriving a
    /// whole readable palette from one hex is a real design problem, not a
    /// conversion; until it is solved, a tenant accent is applied on top of the
    /// default palette by the caller.
    fn from(t: TenantIdentity) -> Self {
        Self {
            app_name: t.app_name,
            display_name: t.display_name,
            tagline: None,
        }
    }
}

/// A complete brand, parsed from the frontmatter of a `brand.md`.
///
/// The Markdown body is *not* normative — it carries design rationale for
/// humans and for the model that may be asked to revise the theme. It is
/// preserved in `notes` so a regeneration prompt can be handed the author's
/// stated intent instead of guessing it from hex values.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_config.ts"
)]
pub struct BrandConfig {
    /// Format version. Unknown future versions are rejected rather than
    /// partially applied — a half-understood brand is worse than none.
    pub schema_version: u32,
    pub identity: BrandIdentity,
    #[ts(optional)]
    pub logo: Option<BrandLogo>,
    /// Absent means "keep the built-in palette" — a brand may rename the
    /// product without restyling it.
    #[ts(optional)]
    pub palette: Option<BrandThemes>,
    /// The Markdown body verbatim, minus the frontmatter delimiters.
    #[ts(optional)]
    pub notes: Option<String>,

    // ---- Build profile (Mode B) ----
    //
    // Everything below takes effect only when a brand is baked into a packaged
    // build. The runtime loader parses these, ignores them, and surfaces a
    // `Severity::Warning` saying so — never an error. A brand file is one
    // artifact describing one brand; which half of it applies depends on who
    // is reading it, not on maintaining two divergent files.
    //
    // These exist as a separate tier because the runtime's restrictions are
    // artifacts of CSP and Tauri's bundling model, not of branding. At build
    // time each dissolves: fonts get bundled so `font-src 'self'` is satisfied,
    // icons are regenerated, and CSS is emitted as a static file CI can lint.
    // Designing the format around Mode A's limits would cap Mode B permanently.
    /// Custom typefaces, bundled into the package. Impossible at runtime:
    /// `font-src 'self'` plus Guard G8 (`cssContract.test.ts`) forbid loading a
    /// face that is not already on disk.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fonts: Option<BrandFonts>,
    /// Installer and OS-level identity. Not reachable at runtime at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bundle: Option<BrandBundle>,
    /// Where this build checks for updates, and the key that signs them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub updater: Option<BrandUpdater>,
    /// Build-level switches over the runtime feature.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub runtime: Option<BrandRuntime>,
}

/// Typefaces to bundle. Each value is a filename resolved against the brand
/// directory, never a URL — a remote face would break both the CSP and offline
/// launch, which is exactly what Guard G8 exists to prevent.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_fonts.ts"
)]
pub struct BrandFonts {
    /// Replaces `--font-ui`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ui: Option<String>,
    /// Replaces `--font-mono`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mono: Option<String>,
    /// Replaces `--font-serif`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub serif: Option<String>,
}

/// Installer/OS identity, patched into `tauri.conf.json` at build time.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_bundle.ts"
)]
pub struct BrandBundle {
    /// `productName` — the `.exe`/`.app` name and Start-menu entry.
    pub product_name: String,
    /// Reverse-DNS bundle id (macOS bundle ID, Windows registry, keychain
    /// namespacing). Changing it makes a genuinely separate application.
    pub identifier: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub publisher: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub copyright: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub short_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub long_description: Option<String>,
}

/// Update infrastructure for a packaged rebrand.
///
/// Both fields are mandatory, and a build that omits the whole `[updater]`
/// section must fail rather than warn. `updater.rs:44-56` already states the
/// rule: "Forks MUST point this at their own infrastructure rather than inherit
/// upstream's." Inheriting it produces a build that polls someone else's
/// manifest and cannot verify its own signatures — a silent, shipped defect.
///
/// Note the endpoint lives in two places: `CONDUIT_UPDATE_BASE` (a build-time
/// env var, which has indirection) and `plugins.updater.endpoints` in
/// `tauri.conf.json` (which does not). A build must patch both.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_updater.ts"
)]
pub struct BrandUpdater {
    /// Full URL of this build's update manifest.
    pub endpoint: String,
    /// The minisign public key this build verifies updates against. Must be the
    /// reseller's own — upstream's key cannot sign their releases.
    pub pubkey: String,
}

/// Build-level switches over the runtime branding feature.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/brand_runtime.ts"
)]
pub struct BrandRuntime {
    /// Whether end users of this packaged build may rebrand it themselves.
    ///
    /// Defaults to `true` so an ordinary build keeps Settings → Branding. A
    /// reseller shipping their own product generally wants `false`: having
    /// already baked their identity in, they rarely want end users editing it
    /// back out.
    #[serde(default = "default_true_bool")]
    pub allow_user_branding: bool,
}

fn default_true_bool() -> bool {
    true
}

/// The only `schema_version` this build understands.
pub const BRAND_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/transport.ts"
)]
pub enum Transport {
    Stdio,
    HttpSse,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/connector_definition.ts"
)]
pub struct ConnectorDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub transport: Transport,
    pub owner: String,
    #[ts(optional)]
    pub icon: Option<String>,
    #[ts(optional)]
    pub support_url: Option<String>,
    #[ts(optional)]
    pub consent_copy: Option<String>,
    #[ts(optional, type = "Record<string, unknown>")]
    pub policy_metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/rollout_channel.ts"
)]
pub enum RolloutChannel {
    #[default]
    Stable,
    Beta,
    Pinned,
    TenantSpecific,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/support_state.ts"
)]
pub enum SupportState {
    Available,
    Degraded,
    AdminDisabled,
    Revoked,
    Unsupported,
    AuthRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/connector_version.ts"
)]
pub struct ConnectorVersion {
    pub id: String,
    pub connector_id: String,
    pub version: String,
    #[ts(type = "Record<string, unknown>")]
    pub transport_config: serde_json::Value,
    #[ts(optional)]
    pub scope_grants: Option<Vec<String>>,
    #[ts(optional)]
    pub capability_allowlist: Option<Vec<String>>,
    #[ts(optional)]
    pub rollout_channel: Option<RolloutChannel>,
    #[ts(optional)]
    pub support_state: Option<SupportState>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/grant_scope.ts"
)]
pub enum GrantScope {
    Tenant,
    Team,
    Seat,
    User,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/grant_status.ts"
)]
pub enum GrantStatus {
    Provisioned,
    Active,
    Revoked,
    Pending,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/connector_grant.ts"
)]
pub struct ConnectorGrant {
    pub id: String,
    pub connector_version_id: String,
    pub scope: GrantScope,
    pub status: GrantStatus,
    #[ts(optional)]
    pub credential_ref: Option<String>,
    #[ts(optional)]
    pub approved_by: Option<String>,
    #[ts(optional)]
    pub revoked_at: Option<String>,
    #[ts(optional)]
    pub notes: Option<String>,
}

// =============================================================================
// Phase 4 — MCP runtime / consent IPC shapes
// =============================================================================

/// A user's decision on a pending tool-consent prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/consent_decision.ts"
)]
pub enum ConsentDecision {
    Approved,
    Denied,
}

// --- MCP resources & prompts in the composer (t0-9) --------------------------

/// One prompt a connected server advertises, flattened for the composer picker
/// from its cached `connector_capabilities` row.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/connector_prompt_info.ts"
)]
pub struct ConnectorPromptInfo {
    pub connector_version_id: String,
    pub connector_name: String,
    pub name: String,
    /// Server-declared description. Untrusted display data.
    #[ts(optional)]
    pub description: Option<String>,
    pub arguments: Vec<ConnectorPromptArgument>,
    /// `true` when this row predates URI/argument capture, so the picker can
    /// offer a refresh instead of showing an argument-less prompt.
    pub stale: bool,
    pub discovered_at: String,
}

/// One declared argument of an MCP prompt.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/connector_prompt_argument.ts"
)]
pub struct ConnectorPromptArgument {
    pub name: String,
    #[ts(optional)]
    pub description: Option<String>,
    pub required: bool,
}

/// One resource a connected server advertises.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/connector_resource_info.ts"
)]
pub struct ConnectorResourceInfo {
    pub connector_version_id: String,
    pub connector_name: String,
    pub name: String,
    /// Empty when the row predates URI capture; `stale` is then `true`.
    pub uri: String,
    #[ts(optional)]
    pub description: Option<String>,
    pub stale: bool,
    pub discovered_at: String,
}

/// The renderer's reference to one attached resource. The URI is pinned
/// against the discovered one before any read.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/resource_ref.ts"
)]
pub struct ResourceRef {
    pub connector_version_id: String,
    pub name: String,
    pub uri: String,
}

/// A resource that could not be included, and why. Surfaced to the user rather
/// than swallowed — a refusal by the reinjection gate arrives this way.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/skipped_resource.ts"
)]
pub struct SkippedResource {
    pub uri: String,
    pub reason: String,
}

/// The sanitized context block for one turn's attached resources, plus what
/// made it in and what did not. `text` is already redacted, reinjection-gated
/// and size-capped — see `connector_runtime::resources`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/resource_block.ts"
)]
pub struct ResourceBlock {
    pub text: String,
    pub included: Vec<ResourceRef>,
    pub skipped: Vec<SkippedResource>,
}

/// Arguments for one `prompts/get` call from the composer picker.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/prompt_arguments.ts"
)]
pub struct PromptArguments {
    pub connector_version_id: String,
    pub name: String,
    #[ts(type = "Record<string, unknown>")]
    pub arguments: serde_json::Value,
}

/// The payload rendered in a tool-consent prompt. Carried by
/// `ConnectorRuntimeEvent::ConsentRequested`. All tenant-authored text
/// (`consent_copy`) and connector output (`arguments`, `data_summary`,
/// `tool_description`) is untrusted display data — redacted before it
/// reaches the renderer.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/consent_prompt.ts"
)]
pub struct ConsentPrompt {
    pub tool_call_id: String,
    pub connector_version_id: String,
    pub connector_name: String,
    pub tool_name: String,
    #[ts(type = "Record<string, unknown>")]
    pub arguments: serde_json::Value,
    /// Declared permission level. The renderer looks up
    /// `consent.permission.<level>` and appends `tool_description` (when
    /// non-empty) to compose the expected-effect text — Rust sends the facts,
    /// not the composed English sentence.
    pub permission_level: PermissionLevel,
    /// The tool declares nothing about what it does, so it asks because it
    /// is unknown, not because it said it changes things. The user can mark
    /// it as only reading (Context → Connectors).
    #[serde(default)]
    pub undeclared: bool,
    /// The tool's own description, as declared by the connector. Untrusted
    /// display data — redacted/truncated upstream like `arguments`.
    pub tool_description: String,
    pub data_summary: String,
    #[ts(optional)]
    pub consent_copy: Option<String>,
    /// Every call asks here (the chat holds an app somebody else made), so
    /// remembering the answer isn't offered.
    #[serde(default)]
    #[ts(as = "Option<bool>", optional)]
    pub every_time: bool,
}

/// Streamed runtime events for a connector lifecycle / tool execution, sent
/// over a per-request Tauri `Channel<ConnectorRuntimeEvent>` (the Phase 1
/// "connector runtime status" + "tool execution status" channel uses).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/connector_runtime_event.ts"
)]
pub enum ConnectorRuntimeEvent {
    ConnectorStarted {
        connector_version_id: String,
        server_name: String,
    },
    ConnectorHealthChanged {
        connector_version_id: String,
        health: String,
        #[ts(optional)]
        last_error: Option<String>,
    },
    ConnectorRevoked {
        connector_version_id: String,
    },
    ConsentRequested {
        prompt: ConsentPrompt,
    },
    ToolCallFinished {
        tool_call_id: String,
        status: ToolCallStatus,
        #[ts(optional)]
        is_error: Option<bool>,
        size_bytes: u64,
        mime_hints: Vec<String>,
        #[ts(optional)]
        error: Option<String>,
    },
}

// =============================================================================
// License Types
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/license_claims.ts"
)]
pub struct LicenseClaims {
    pub tenant_id: String,
    pub seat_id: String,
    pub tier: String,
    pub exp: u64,
    pub config_version: String,
    #[ts(optional)]
    pub feature_flags: Option<Vec<String>>,
    #[ts(optional)]
    pub offline_grace_deadline: Option<u64>,
    #[ts(optional)]
    pub key_set_version: Option<String>,
    #[ts(optional)]
    pub issued_at: Option<u64>,
}

// =============================================================================
// App Shell Configuration (IPC schema shared with the renderer)
// =============================================================================
//
// These are the data shapes that cross the Tauri IPC boundary for settings and
// credentials. They live in the shared schema crate so the renderer's TS is
// generated from the same source as the desktop's Rust (C1). Behavior (defaults,
// validation, keychain access) stays in the desktop crate.

/// `Dark` is the default (see `AppSettings::default`): the app ships a dark
/// look, and `System` would hand a first-run light-mode machine a light window
/// before the user has expressed any preference. `System` stays available and
/// still tracks the OS from the moment it is chosen.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../packages/config-schema/src/generated/theme.ts")]
pub enum Theme {
    System,
    Dark,
    Light,
}

/// `System` is the default: the interface follows the OS by reading the
/// webview's `navigator.language` rather than assuming English, and a fresh
/// install should not need a trip to Settings before it looks right. This is
/// one setting, not two — it drives both the language the interface renders
/// in and the language the model is asked to reply in (D12 of the
/// localization plan), because a UI in German that replies in English reads
/// as broken, not as a feature. The region-qualified variants are spelled the
/// way BCP 47 spells them (`pt-BR`, `zh-CN`), not the way `camelCase` would
/// spell them, because the renderer matches this value against the same
/// locale table the marketing site uses, and that table is keyed by the BCP
/// 47 tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/language_setting.ts"
)]
pub enum LanguageSetting {
    #[default]
    System,
    En,
    De,
    Es,
    Fr,
    Ja,
    Ko,
    #[serde(rename = "pt-BR")]
    #[ts(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "zh-CN")]
    #[ts(rename = "zh-CN")]
    ZhCn,
}

/// Where provider secrets are stored (V9 design spec §2.6).
///
/// `Os` is the default and the only mode with real OS-level protection: the
/// platform keychain guards the secret with the user's login session.
///
/// `File` exists for machines that have no usable keychain — headless CI, a
/// locked-down container, a Linux box with no Secret Service. It is a strictly
/// weaker posture and the app says so. Its key comes from the environment
/// (`CONDUIT_CREDENTIAL_KEY`), never from a file beside the ciphertext: a key
/// stored next to what it encrypts is obfuscation wearing encryption's clothes,
/// and the setting would be misreporting the protection it provides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/keychain_mode.ts"
)]
pub enum KeychainMode {
    #[default]
    Os,
    File,
}

/// How the app acts on updates *on its own*.
///
/// Orthogonal to [`AppSettings::update_check_enabled`], which remains the hard
/// off-switch: when that is `false` nothing here runs and no request leaves the
/// machine, whatever this is set to. This only decides what happens when checks
/// are permitted at all.
///
/// Defaults to [`UpdatePolicy::Manual`] — today's behaviour — and that default
/// is also the upgrade path. There is no settings migration runner, so a
/// `settings.json` written before this field existed deserializes to `Manual`
/// and nobody is silently moved onto a background network schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/update_policy.ts"
)]
pub enum UpdatePolicy {
    /// Only the explicit "Check now" button reaches the network.
    #[default]
    Manual,
    /// Check on a schedule and surface a toast when something is found.
    /// Installing stays a deliberate click.
    Notify,
    /// Check on a schedule, verify and stage the payload, then apply it the
    /// next time the user quits. Never restarts the app out from under them.
    Automatic,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/provider_endpoint_config.ts"
)]
pub struct ProviderEndpointConfig {
    #[ts(optional)]
    pub base_url: Option<String>,
    #[ts(optional)]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/app_settings.ts"
)]
pub struct AppSettings {
    pub active_provider: String,
    pub active_model: String,
    pub local_only: bool,
    pub diagnostics_enabled: bool,
    pub theme: Theme,
    /// Phase 1 of the localization plan: `"system"` (default) follows the OS
    /// via the webview's `navigator.language`; any other value pins both the
    /// interface language and the language the model replies in (D12).
    /// Existing settings files predate this field, so it must default rather
    /// than fail to deserialize.
    #[serde(default)]
    pub language: LanguageSetting,
    #[serde(default)]
    pub provider_endpoints: HashMap<String, ProviderEndpointConfig>,
    /// Prices the user set per model, taking precedence over the provider's
    /// own listing and the bundled snapshot. See `pricing::resolve_price`.
    #[serde(default)]
    pub model_price_overrides: Vec<ModelPriceOverride>,
    /// Phase 5: origins a rendered HTML/JS artifact may load passive resources
    /// (images/fonts/styles) from. Default empty → fully offline artifacts
    /// (`connect-src 'none'`, no remote scripts regardless). Validated as
    /// absolute http(s) URLs on save. See `buildArtifactCsp` + the artifact
    /// rendering security decision record.
    #[serde(default)]
    pub artifact_remote_allowlist: Vec<String>,
    /// Phase 6: whether rendered artifacts (markdown, html, code, json) receive
    /// app-like base styling (typography, spacing, colors) in the preview pane.
    /// Defaults true so previews feel native; user can disable in Settings.
    #[serde(default = "default_true")]
    pub artifact_styled_preview: bool,
    /// ADR-010: whether HTML artifacts may ask to contact sites. On: a page's
    /// first request to a site waits for the user to allow it (per page, per
    /// site). Off: every request fails without asking. Local-only mode refuses
    /// them regardless.
    #[serde(default = "default_true")]
    pub artifact_network_enabled: bool,
    /// ADR-007 "Full web access": give every page full web access, as if the
    /// reader had allowed it for each one (its frame loads scripts, images,
    /// fonts and media from any https site). Off by default; `None` — what
    /// every settings file written before this field reads as — is off. Has
    /// no effect while pages can't connect (local-only, or the switch above).
    #[serde(default)]
    #[ts(optional)]
    pub artifact_full_web_access: Option<bool>,
    /// Workflow agents using this computer: off unless set (see
    /// [`WorkflowComputerSettings`]).
    #[serde(default)]
    #[ts(optional)]
    pub workflow_computer: Option<WorkflowComputerSettings>,
    /// Keep running in the tray when the main window is closed, so scheduled
    /// workflows still run. Off by default: closing the window quits, as it
    /// always did. Offered once, the first time a schedule is switched on.
    #[serde(default)]
    pub close_to_tray: bool,
    /// Whether that one-time offer has been made (whatever the answer).
    #[serde(default)]
    pub close_to_tray_offered: bool,
    /// Phase 6: which update channel the client checks. Consumer UI only offers
    /// `Stable`/`Beta`; `Pinned`/`TenantSpecific` are reserved for Phase 7/8/9.
    /// Defaults to `Stable`. Drives the updater endpoint URL in `updater.rs`.
    #[serde(default)]
    pub update_channel: RolloutChannel,
    /// Phase 6: whether the app may check for updates at all. Defaults `true`
    /// but is a checkbox, and it is the hard off-switch: while it is `false`,
    /// neither "Check now" nor the background scheduler makes a request.
    #[serde(default = "default_true")]
    pub update_check_enabled: bool,
    /// Whether the app checks — and installs — on its own, and how far it goes
    /// when it does. Defaults to [`UpdatePolicy::Manual`], which is the
    /// pre-existing behaviour: nothing happens without a button press. Only
    /// meaningful while `update_check_enabled` is true.
    #[serde(default)]
    pub update_policy: UpdatePolicy,
    /// The app version this profile last ran, so the first launch after an
    /// update can say so once, with a link to what's new. Unset on profiles
    /// from before it existed (rc.34 and older).
    #[serde(default)]
    #[ts(optional)]
    pub last_seen_version: Option<String>,
    /// Phase 6: first-run onboarding completion flag. `false` until the user
    /// finishes the BYOK gate; `App.tsx` renders `<Onboarding>` instead of the
    /// workspace while false (and while no provider credential is configured).
    #[serde(default)]
    pub onboarding_completed: bool,
    /// Whether first-run examples were considered for this profile: set
    /// once, when onboarding finishes, whether or not any were added, so
    /// examples are never added again (see `first_run_examples`).
    #[serde(default)]
    pub examples_seeded: bool,
    /// Phase 7: whether web search is enabled globally. Off by default.
    /// Honored only when the active provider is non-local; ignored when
    /// `local_only` is true (see `agent-web-search` spec).
    #[serde(default)]
    pub web_search_enabled: bool,
    /// Phase 7: persistent web search defaults. Per-turn overrides on
    /// `ProviderRequest.web_search` win.
    #[serde(default)]
    pub web_search: WebSearchDefaults,
    /// Phase 7 / M-WebSearch: first-use consent acknowledgement. `false`
    /// until the user has seen and accepted the one-time consent dialog
    /// for web search. The dialog surfaces when the user first enables
    /// `web_search_enabled` (settings) or flips the per-turn search toggle
    /// (chat bar). The consent copy is untrusted display data that the
    /// renderer renders but never executes.
    #[serde(default)]
    pub web_search_consent_acknowledged: bool,
    /// t0-8: first-use consent acknowledgement for image generation. `false`
    /// until the user has seen and accepted the one-time consent dialog. The
    /// dialog surfaces the first time an image-generation tool call would
    /// otherwise reach a provider. Mirrors `web_search_consent_acknowledged`.
    #[serde(default)]
    pub image_generation_consent_acknowledged: bool,
    /// t1-6: provider ids the user has agreed may receive knowledge-base
    /// document text for embedding. Empty until the first import is consented
    /// to.
    ///
    /// Deliberately a **list of provider ids**, not a single bool. Embedding a
    /// document sends its text to whichever provider owns the collection, so
    /// consent granted for one provider must not authorise another: adding a
    /// collection on OpenAI after consenting to OpenRouter re-prompts. A bool
    /// would silently inherit, which is the failure this feature can least
    /// afford.
    #[serde(default)]
    pub embedding_consent_providers: Vec<String>,
    /// t1-6: one-time acknowledgement of the PDF import notice (extraction
    /// happens locally; it is imperfect, and a scanned PDF yields nothing).
    /// Shown on the first PDF import into any collection and never again —
    /// not per file, not per collection.
    #[serde(default)]
    pub pdf_import_notice_acknowledged: bool,
    /// Agent loop guardrails: max provider rounds and wall-clock budget per turn.
    #[serde(default)]
    pub agent: AgentGuardrails,
    /// V9 §2.6: where provider secrets live. Defaults to the OS keychain; the
    /// file-backed store is an escape hatch for machines without one. Existing
    /// settings files predate the field, so it must default rather than fail
    /// to deserialize.
    #[serde(default)]
    pub keychain_mode: KeychainMode,
    /// White-label Mode A: whether the on-disk `brand.md` (if any) is loaded
    /// and applied. Defaults `false` — an unbranded install stays unbranded
    /// even if a stray `brand.md` exists, so branding is always an opt-in
    /// action rather than something that can silently activate itself. There
    /// is no settings migration runner in this codebase, so `#[serde(default)]`
    /// is the entire back-compat story for existing settings files.
    #[serde(default)]
    pub branding_enabled: bool,
    /// Workspace file tools (read/write/edit/glob/grep). Off by default;
    /// requires a chosen `workspace_root` and consent acknowledgement.
    #[serde(default)]
    pub workspace_tools_enabled: bool,
    /// Absolute path to the sandbox root for workspace tools. `None` until
    /// the user picks a folder in Settings.
    #[serde(default)]
    pub workspace_root: Option<String>,
    /// First-use consent for workspace file tools (disk mutation + path policy).
    #[serde(default)]
    pub workspace_tools_consent_acknowledged: bool,
    /// Default generation parameters for new chats. Per-conversation overrides
    /// live on `Conversation.generation_controls`. `None` = provider defaults.
    #[serde(default)]
    pub generation_controls: Option<GenerationControls>,
    /// Default user instructions appended as a reserved system-prompt block.
    /// Per-conversation overrides live on `Conversation.user_instructions`.
    /// App-level value lives in settings.json (plaintext); conversation-level
    /// value is encrypted at rest like prompt bodies.
    #[serde(default)]
    pub user_instructions: Option<String>,
    /// t1-3: when true, auto-summarize older turns once context fill crosses
    /// `context_compact_threshold_percent`. Defaults on.
    #[serde(default = "default_true")]
    pub context_compact_enabled: bool,
    /// t1-3: percent of the model context window that triggers auto-compact.
    /// Clamped to 85–95 on write. Default 90.
    #[serde(default = "default_compact_threshold")]
    pub context_compact_threshold_percent: u8,
    /// t1-5: inject saved memory facts into the system prompt. Disable-all
    /// stops injection immediately; stored items are kept.
    #[serde(default = "default_true")]
    pub memory_enabled: bool,
    /// ADR-011: the user's main colour (accent), one per mode. Absent means
    /// the design's own accent (coral in dark, indigo in light).
    #[serde(default)]
    pub accent: AccentOverride,
    /// Daily spend alert, in US dollars. Once today's estimated cost (the
    /// "Today" figure in Settings → Usage & Cost) passes this amount after a
    /// turn, the app shows one notice for the day. It never blocks or cancels
    /// anything. `None` — the default, and what every settings file written
    /// before this field reads as — means off. Validated by
    /// [`daily_spend_alert_is_valid`] on write.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub daily_spend_alert_usd: Option<f64>,
    /// The system-wide shortcut that opens the small quick-ask box, in the
    /// global-shortcut plugin's syntax (e.g. `Ctrl+Shift+Space`). `None` — the
    /// default, and what every settings file written before this field reads
    /// as — means off: nothing is registered with the OS.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub quick_ask_shortcut: Option<String>,
    /// Whether a model accepts images, as the user set it per model. An entry
    /// wins over what the provider reports and over the name rule; a model
    /// with no entry is automatic. `None` — every settings file written
    /// before this field — means no entries.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub model_image_input_overrides: Option<Vec<ModelImageInputOverride>>,
    /// The provider dictation sends recordings to (`openai`, `openrouter` or
    /// `groq`). `None` — the default, and what every settings file written
    /// before this field reads as — means automatic: the active provider when
    /// it can transcribe, else the first of those with a saved key.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub dictation_provider: Option<String>,
    /// Whether the composer shows the microphone button. `None` — the
    /// default, and what every settings file written before this field reads
    /// as — is shown; `Some(false)` hides it and changes nothing else.
    #[serde(default)]
    #[ts(optional)]
    pub dictation_button: Option<bool>,
}

/// The largest daily spend alert accepted, in US dollars. A typo guard (an
/// extra zero or two), not a rule about how much anyone may spend.
pub const MAX_DAILY_SPEND_ALERT_USD: f64 = 100_000.0;

/// A daily spend alert is a finite amount above zero and at most
/// [`MAX_DAILY_SPEND_ALERT_USD`]. Zero is not "alert on any spend": an alert
/// that fires on the first cent is noise, and off is expressed as `None`.
pub fn daily_spend_alert_is_valid(usd: f64) -> bool {
    usd.is_finite() && usd > 0.0 && usd <= MAX_DAILY_SPEND_ALERT_USD
}

/// ADR-011: a main-colour override per mode, as `#rrggbb`. Each mode is
/// independent; `None` keeps the design's default for that mode. The renderer
/// derives the rest of the accent family (text, soft fill, border, the colour
/// of text on it) and refuses a colour that would not be legible.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/accent_override.ts"
)]
pub struct AccentOverride {
    #[serde(default)]
    #[ts(optional)]
    pub dark: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub light: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_compact_threshold() -> u8 {
    90
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            active_provider: "anthropic".to_string(),
            active_model: "claude-sonnet-4".to_string(),
            local_only: true,
            diagnostics_enabled: true,
            theme: Theme::Dark,
            language: LanguageSetting::System,
            provider_endpoints: HashMap::new(),
            model_price_overrides: Vec::new(),
            artifact_remote_allowlist: Vec::new(),
            artifact_styled_preview: true,
            artifact_network_enabled: true,
            artifact_full_web_access: None,
            workflow_computer: None,
            close_to_tray: false,
            close_to_tray_offered: false,
            update_channel: RolloutChannel::Stable,
            update_check_enabled: true,
            update_policy: UpdatePolicy::Manual,
            last_seen_version: None,
            onboarding_completed: false,
            examples_seeded: false,
            web_search_enabled: false,
            web_search: WebSearchDefaults::default(),
            web_search_consent_acknowledged: false,
            image_generation_consent_acknowledged: false,
            embedding_consent_providers: Vec::new(),
            pdf_import_notice_acknowledged: false,
            agent: AgentGuardrails::default(),
            keychain_mode: KeychainMode::default(),
            branding_enabled: false,
            workspace_tools_enabled: false,
            workspace_root: None,
            workspace_tools_consent_acknowledged: false,
            generation_controls: None,
            user_instructions: None,
            context_compact_enabled: true,
            context_compact_threshold_percent: 90,
            memory_enabled: true,
            accent: AccentOverride::default(),
            daily_spend_alert_usd: None,
            quick_ask_shortcut: None,
            model_image_input_overrides: None,
            dictation_provider: None,
            dictation_button: None,
        }
    }
}

/// Deserialize a patch field where `null` means "clear" and a missing field
/// means "leave unchanged". Plain `Option<Option<T>>` reads both as `None`, so
/// clearing Max tokens, temperature or instructions in Settings was silently
/// ignored and the old value stayed.
fn clearable<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/settings_patch.ts"
)]
pub struct SettingsPatch {
    #[ts(optional)]
    pub active_provider: Option<String>,
    #[ts(optional)]
    pub active_model: Option<String>,
    #[ts(optional)]
    pub local_only: Option<bool>,
    #[ts(optional)]
    pub diagnostics_enabled: Option<bool>,
    #[ts(optional)]
    pub theme: Option<Theme>,
    #[ts(optional)]
    pub language: Option<LanguageSetting>,
    #[ts(optional)]
    pub provider_endpoints: Option<HashMap<String, ProviderEndpointConfig>>,
    /// Replace the per-model price overrides. Every price must pass
    /// `pricing::price_is_valid` or the whole update is rejected.
    #[ts(optional)]
    pub model_price_overrides: Option<Vec<ModelPriceOverride>>,
    /// Replace the artifact remote allowlist. Each entry must be an absolute
    /// http(s) URL or the whole update is rejected.
    #[ts(optional)]
    pub artifact_remote_allowlist: Option<Vec<String>>,
    #[ts(optional)]
    pub artifact_styled_preview: Option<bool>,
    #[ts(optional)]
    pub artifact_network_enabled: Option<bool>,
    #[ts(optional)]
    pub artifact_full_web_access: Option<bool>,
    /// Replace the workflow computer settings. Every deny rule must parse.
    #[ts(optional)]
    pub workflow_computer: Option<WorkflowComputerSettings>,
    #[ts(optional)]
    pub close_to_tray: Option<bool>,
    #[ts(optional)]
    pub close_to_tray_offered: Option<bool>,
    #[ts(optional)]
    pub update_channel: Option<RolloutChannel>,
    #[ts(optional)]
    pub update_check_enabled: Option<bool>,
    #[ts(optional)]
    pub update_policy: Option<UpdatePolicy>,
    #[ts(optional)]
    pub last_seen_version: Option<String>,
    #[ts(optional)]
    pub onboarding_completed: Option<bool>,
    #[ts(optional)]
    pub examples_seeded: Option<bool>,
    /// Phase 7: master web search toggle. The renderer also enforces UI
    /// gating on `local_only` and provider capability.
    #[ts(optional)]
    pub web_search_enabled: Option<bool>,
    /// Phase 7: replace the persistent web search defaults. Each domain-list
    /// entry must be a bare host (no http(s) prefix) and ≤253 chars; entries
    /// are capped at 100 per list (provider limit).
    #[ts(optional)]
    pub web_search: Option<WebSearchDefaults>,
    /// Phase 7 / M-WebSearch: first-use consent acknowledgement.
    #[ts(optional)]
    pub web_search_consent_acknowledged: Option<bool>,
    /// t0-8: first-use consent acknowledgement for image generation.
    #[ts(optional)]
    pub image_generation_consent_acknowledged: Option<bool>,
    /// t1-6: replace the set of provider ids allowed to receive document text
    /// for embedding. A full replace, not an append, so consent can be
    /// withdrawn by sending a shorter list.
    #[ts(optional)]
    pub embedding_consent_providers: Option<Vec<String>>,
    /// t1-6: one-time acknowledgement of the PDF import notice.
    #[ts(optional)]
    pub pdf_import_notice_acknowledged: Option<bool>,
    /// Update agent loop guardrails field by field. Values are validated on save.
    #[ts(optional)]
    pub agent: Option<AgentGuardrailsPatch>,
    /// White-label Mode A: toggle whether the on-disk `brand.md` is loaded
    /// and applied. See `AppSettings::branding_enabled`.
    #[ts(optional)]
    pub branding_enabled: Option<bool>,
    #[ts(optional)]
    pub workspace_tools_enabled: Option<bool>,
    #[ts(optional)]
    #[serde(default, deserialize_with = "clearable")]
    pub workspace_root: Option<Option<String>>,
    #[ts(optional)]
    pub workspace_tools_consent_acknowledged: Option<bool>,
    /// Replace or clear app-default generation controls. `Some(None)` clears.
    #[ts(optional)]
    #[serde(default, deserialize_with = "clearable")]
    pub generation_controls: Option<Option<GenerationControls>>,
    /// Replace or clear app-default user instructions. `Some(None)` clears.
    #[ts(optional)]
    #[serde(default, deserialize_with = "clearable")]
    pub user_instructions: Option<Option<String>>,
    /// t1-3: toggle auto context compaction.
    #[ts(optional)]
    pub context_compact_enabled: Option<bool>,
    /// t1-3: compact threshold percent (85–95).
    #[ts(optional)]
    pub context_compact_threshold_percent: Option<u8>,
    /// t1-5: disable-all for memory injection.
    #[ts(optional)]
    pub memory_enabled: Option<bool>,
    /// ADR-011: replace the main-colour override (both modes at once).
    #[ts(optional)]
    #[serde(default)]
    pub accent: Option<AccentOverride>,
    /// Set or clear the daily spend alert (US dollars). `Some(None)` — a JSON
    /// `null` — turns it off; a value must pass `daily_spend_alert_is_valid`.
    #[ts(optional)]
    #[serde(default, deserialize_with = "clearable")]
    pub daily_spend_alert_usd: Option<Option<f64>>,
    /// Set or clear the quick-ask shortcut. `Some(None)` — a JSON `null` —
    /// turns it off; a value needs a modifier and one other key.
    #[ts(optional)]
    #[serde(default, deserialize_with = "clearable")]
    pub quick_ask_shortcut: Option<Option<String>>,
    /// Replace the per-model image settings. Each entry needs a provider and
    /// a model; a later entry for the same model replaces an earlier one.
    /// A JSON `null` (what a full-settings save sends when none were ever
    /// set) leaves them as they are.
    #[ts(optional = nullable)]
    pub model_image_input_overrides: Option<Vec<ModelImageInputOverride>>,
    /// Set or clear the dictation provider. `Some(None)` — a JSON `null` —
    /// returns to automatic; a value must be a provider that can transcribe.
    #[ts(optional)]
    #[serde(default, deserialize_with = "clearable")]
    pub dictation_provider: Option<Option<String>>,
    #[ts(optional)]
    pub dictation_button: Option<bool>,
}

/// A model offered by a provider. Returned by `list_models` over IPC.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/model_info.ts"
)]
pub struct ModelInfo {
    pub id: String,
    #[ts(optional)]
    pub display_name: Option<String>,
    /// The price the provider itself reported in its model listing. Only
    /// OpenRouter does this today; every other provider leaves it empty and
    /// prices come from the bundled snapshot (see `pricing`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub price: Option<ModelPrice>,
    /// Whether the provider's own listing says this model takes file (PDF)
    /// input. Only OpenRouter reports it (`file` in the model's
    /// `architecture.input_modalities`), and its catalogue is the only way to
    /// know: it fronts hundreds of models whose ids say nothing about PDF
    /// support. `None` for every other provider, whose PDF support is a static
    /// table (`vision::model_accepts_pdf`). Kept in-process only (the desktop
    /// crate records it next to the listed prices); the renderer never needs
    /// it, so it is not part of the IPC shape.
    #[serde(skip)]
    #[ts(skip)]
    pub accepts_file_input: Option<bool>,
    /// Whether the provider's own listing says this model takes images
    /// (`image` in OpenRouter's `architecture.input_modalities`). `None`
    /// elsewhere. In-process only, like `accepts_file_input`.
    #[serde(skip)]
    #[ts(skip)]
    pub accepts_image_input: Option<bool>,
}

/// What one model costs, in USD per million tokens.
///
/// A missing cache price means the source did not publish one; cost estimates
/// then charge those tokens at the input price, which is the most a provider
/// bills for them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/model_price.ts"
)]
pub struct ModelPrice {
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cache_read_per_mtok: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cache_write_per_mtok: Option<f64>,
}

/// Where a resolved price came from, so the UI can say how far to trust it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/price_source.ts"
)]
pub enum PriceSource {
    /// The user typed it in Settings.
    Override,
    /// The provider reported it in its model listing this session (OpenRouter).
    Provider,
    /// The models.dev snapshot bundled with this release.
    Snapshot,
    /// A model no longer in the snapshot, priced from Conduit's own table so
    /// older usage keeps a cost.
    Retired,
    /// A local provider (Ollama, LM Studio): no per-token cost.
    Local,
}

/// A model's price together with its source.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/resolved_model_price.ts"
)]
pub struct ResolvedModelPrice {
    pub price: ModelPrice,
    pub source: PriceSource,
}

/// A price the user set for one model, taking precedence over every other
/// source. This is how a custom endpoint, or a model the snapshot lacks or has
/// wrong, gets a cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/model_price_override.ts"
)]
pub struct ModelPriceOverride {
    pub provider_id: String,
    pub model_id: String,
    pub price: ModelPrice,
}

/// The user's answer to "does this model accept images?" for one model,
/// taking precedence over the provider's listing and the name rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/model_image_input_override.ts"
)]
pub struct ModelImageInputOverride {
    pub provider_id: String,
    pub model_id: String,
    pub accepts_images: bool,
}

/// Request body for storing a provider secret in the OS keychain.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/credential_request.ts"
)]
pub struct CredentialRequest {
    pub provider_id: String,
    pub secret: String,
}

/// Result of a credential lookup/store — never carries the secret itself,
/// only a `keychain://` reference. M2: the keychain is the sole source of truth.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/credential_summary.ts"
)]
pub struct CredentialSummary {
    pub provider_id: String,
    pub credential_ref: String,
    pub stored_in_keychain: bool,
}

// =============================================================================
// Research: a planned, budgeted web research run that ends in a cited report
// =============================================================================

/// How much a research run may spend; picks its [`ResearchBudget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_depth.ts"
)]
pub enum ResearchDepth {
    Quick,
    #[default]
    Standard,
    Deep,
}

impl ResearchDepth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Standard => "standard",
            Self::Deep => "deep",
        }
    }

    /// `quick` / `standard` / `deep`, any case; `None` for anything else.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "quick" => Some(Self::Quick),
            "standard" => Some(Self::Standard),
            "deep" => Some(Self::Deep),
            _ => None,
        }
    }

    /// The limits a run at this depth works within.
    pub fn budget(self) -> ResearchBudget {
        let (searches, pages, tokens, minutes) = match self {
            Self::Quick => (8, 15, 150_000, 10),
            Self::Standard => (20, 40, 400_000, 20),
            Self::Deep => (50, 100, 1_000_000, 40),
        };
        ResearchBudget {
            searches,
            pages,
            tokens,
            minutes,
        }
    }
}

/// Where a research run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_status.ts"
)]
pub enum ResearchStatus {
    Planning,
    AwaitingApproval,
    Running,
    Done,
    Failed,
    Stopped,
}

impl ResearchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planning => "planning",
            Self::AwaitingApproval => "awaitingApproval",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "planning" => Self::Planning,
            "awaitingApproval" => Self::AwaitingApproval,
            "running" => Self::Running,
            "done" => Self::Done,
            "failed" => Self::Failed,
            "stopped" => Self::Stopped,
            _ => return None,
        })
    }

    /// The run has ended and will not change again.
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Stopped)
    }
}

/// Limits on one research run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_budget.ts"
)]
pub struct ResearchBudget {
    pub searches: u32,
    pub pages: u32,
    pub tokens: u32,
    pub minutes: u32,
}

/// What a run sets out to answer; planned by the model, edited and approved
/// by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_brief.ts"
)]
pub struct ResearchBrief {
    pub question: String,
    /// 1 to 6.
    pub sub_questions: Vec<String>,
    /// Limits to keep to, e.g. "US, 2025–2026".
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub prefer_domains: Vec<String>,
    #[serde(default)]
    pub avoid_domains: Vec<String>,
    #[serde(default)]
    pub depth: ResearchDepth,
}

/// A running research run's counters, for the live card.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_progress.ts"
)]
pub struct ResearchProgress {
    /// `searching`, `reading`, `extracting`, `checking gaps`, `writing` or
    /// `verifying`; empty before the run starts.
    pub phase: String,
    pub searches_used: u32,
    pub searches_limit: u32,
    pub pages_read: u32,
    pub pages_limit: u32,
    pub claims: u32,
    pub current_url: Option<String>,
    pub tokens_used: u32,
}

/// What became of a page a run tried to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_source_status.ts"
)]
pub enum ResearchSourceStatus {
    Read,
    Empty,
    Failed,
    Skipped,
}

impl ResearchSourceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Empty => "empty",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "read" => Self::Read,
            "empty" => Self::Empty,
            "skipped" => Self::Skipped,
            _ => Self::Failed,
        }
    }
}

/// One page a run read (or tried to).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_source.ts"
)]
pub struct ResearchSource {
    pub id: String,
    pub url: String,
    pub title: Option<String>,
    pub host: String,
    pub fetched_at: String,
    pub status: ResearchSourceStatus,
    /// Verified claims citing it.
    pub claims: u32,
    /// Its `[^n]` in the report, if the report cites it.
    pub footnote: Option<u32>,
}

/// A research run, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_run.ts"
)]
pub struct ResearchRun {
    pub id: String,
    pub conversation_id: String,
    /// The assistant message the run's card belongs to.
    pub message_id: String,
    pub status: ResearchStatus,
    /// `None` while planning.
    pub brief: Option<ResearchBrief>,
    /// For the brief's depth (Standard until planned).
    pub budget: ResearchBudget,
    pub progress: ResearchProgress,
    /// The Markdown report artifact.
    pub artifact_id: Option<String>,
    /// Markdown, the same as the report's Summary section.
    pub summary: Option<String>,
    pub sources: Vec<ResearchSource>,
    /// Sub-questions no verified claim answers.
    pub unanswered: Vec<String>,
    /// Claims dropped because their quote wasn't found in the source.
    pub unverified_dropped: u32,
    pub error: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

/// Payload of the app-wide `research-run-updated` event, sent after every
/// status or progress change; the renderer refetches the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../packages/config-schema/src/generated/research_run_updated.ts"
)]
pub struct ResearchRunUpdated {
    pub run_id: String,
    pub status: ResearchStatus,
}

#[cfg(test)]
mod language_setting_tests {
    use super::*;

    #[test]
    fn default_is_system() {
        assert_eq!(LanguageSetting::default(), LanguageSetting::System);
    }

    #[test]
    fn pt_br_round_trips_as_bcp47_tag() {
        let json = serde_json::to_string(&LanguageSetting::PtBr).expect("serialize");
        assert_eq!(json, "\"pt-BR\"");
        let back: LanguageSetting = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, LanguageSetting::PtBr);
    }

    #[test]
    fn zh_cn_round_trips_as_bcp47_tag() {
        let json = serde_json::to_string(&LanguageSetting::ZhCn).expect("serialize");
        assert_eq!(json, "\"zh-CN\"");
        let back: LanguageSetting = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, LanguageSetting::ZhCn);
    }

    #[test]
    fn settings_json_without_language_key_defaults_to_system() {
        // The real-world upgrade path: a `settings.json` written before this
        // field existed has no `language` key at all, and must still
        // deserialize — the whole point of `#[serde(default)]` here.
        let json = r#"{
            "activeProvider": "anthropic",
            "activeModel": "claude-sonnet-4",
            "localOnly": true,
            "diagnosticsEnabled": true,
            "theme": "dark"
        }"#;
        let settings: AppSettings = serde_json::from_str(json).expect("deserialize");
        assert_eq!(settings.language, LanguageSetting::System);
    }
}

#[cfg(test)]
mod update_policy_tests {
    use super::*;

    #[test]
    fn default_is_manual() {
        assert_eq!(UpdatePolicy::default(), UpdatePolicy::Manual);
        assert_eq!(AppSettings::default().update_policy, UpdatePolicy::Manual);
    }

    #[test]
    fn settings_json_without_update_policy_defaults_to_manual() {
        // The upgrade path that matters: every `settings.json` written before
        // this field existed belongs to a user who was promised updates are
        // never automatic. `#[serde(default)]` is the only thing standing
        // between them and a background network schedule they did not choose —
        // there is no settings migration runner to catch this elsewhere.
        let json = r#"{
            "activeProvider": "anthropic",
            "activeModel": "claude-sonnet-4",
            "localOnly": true,
            "diagnosticsEnabled": true,
            "theme": "dark",
            "updateCheckEnabled": true
        }"#;
        let settings: AppSettings = serde_json::from_str(json).expect("deserialize");
        assert_eq!(settings.update_policy, UpdatePolicy::Manual);
        assert!(settings.update_check_enabled);
    }

    #[test]
    fn policy_round_trips_as_camel_case() {
        for (policy, expected) in [
            (UpdatePolicy::Manual, "\"manual\""),
            (UpdatePolicy::Notify, "\"notify\""),
            (UpdatePolicy::Automatic, "\"automatic\""),
        ] {
            let json = serde_json::to_string(&policy).expect("serialize");
            assert_eq!(json, expected);
            let back: UpdatePolicy = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back, policy);
        }
    }

    #[test]
    fn policy_is_independent_of_the_master_toggle() {
        // A remembered `Automatic` with checks switched off must stay
        // `Automatic` on disk. The scheduler reads both and refuses to run;
        // the setting itself is not what enforces that, so it is not what
        // should be reset.
        let json = r#"{
            "activeProvider": "anthropic",
            "activeModel": "claude-sonnet-4",
            "localOnly": true,
            "diagnosticsEnabled": true,
            "theme": "dark",
            "updateCheckEnabled": false,
            "updatePolicy": "automatic"
        }"#;
        let settings: AppSettings = serde_json::from_str(json).expect("deserialize");
        assert_eq!(settings.update_policy, UpdatePolicy::Automatic);
        assert!(!settings.update_check_enabled);
    }
}

#[cfg(test)]
mod settings_patch_tests {
    use super::*;

    #[test]
    fn null_clears_and_a_missing_field_leaves_the_setting_alone() {
        let cleared: SettingsPatch = serde_json::from_value(serde_json::json!({
            "generationControls": null,
            "userInstructions": null,
            "workspaceRoot": null,
        }))
        .unwrap();
        assert!(matches!(cleared.generation_controls, Some(None)));
        assert!(matches!(cleared.user_instructions, Some(None)));
        assert!(matches!(cleared.workspace_root, Some(None)));

        let untouched: SettingsPatch = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(untouched.generation_controls.is_none());
        assert!(untouched.user_instructions.is_none());
        assert!(untouched.workspace_root.is_none());

        let set: SettingsPatch = serde_json::from_value(serde_json::json!({
            "generationControls": { "maxTokens": 2048 },
        }))
        .unwrap();
        assert!(matches!(
            set.generation_controls,
            Some(Some(GenerationControls {
                max_tokens: Some(2048),
                ..
            }))
        ));
    }
}
