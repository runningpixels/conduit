use crate::event_sink::EventSink;
use crate::{
    agent_tools,
    db::repository::{conversations, drafts, event_log, messages, tool_calls, usage_summary},
    state::AppState,
};
use futures::StreamExt;
use mcp_runtime::validate_reinjection;
use provider_core::{
    schema::{
        AppError, AskUserField, ConnectorRuntimeEvent, Message, MessagePart, MessagePartKind,
        MessageRole, ProviderEvent, ProviderRequest, ToolCallRecord, ToolCallStatus,
    },
    AdapterContext, ModelInfo,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use uuid::Uuid;

/// Who is responsible for telling the UI that the turn is over.
///
/// The renderer treats `MessageComplete` as end-of-turn: it settles the stream
/// and discards every event that arrives afterwards. A multi-round agent turn
/// emits one `MessageComplete` per round, so forwarding the first one made the
/// UI drop everything the model produced after its first tool call — the final
/// answer was generated and persisted, but never displayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionDelivery {
    /// Single-round path: the round forwards `MessageComplete` itself.
    Immediate,
    /// Agent loop: the round withholds `MessageComplete` and hands it back in
    /// [`RoundOutcome::completion_event`], so the loop can emit exactly one
    /// terminal event once every round is done.
    Deferred,
}

/// Persistence identity for one provider round.
///
/// Continuation HTTP requests mint a fresh `ProviderRequest.request_id`. Folding
/// under that id would split one user send into multiple assistant bubbles, so
/// the agent loop always passes the canonical turn id here.
pub struct ProviderRoundBind<'a> {
    /// Event log + assistant message row for this user turn.
    pub persist_request_id: &'a str,
    /// Remove this round from the active-stream map when it ends.
    /// Single-round callers pass true. The agent loop registers once under the
    /// canonical id and cleans up after the last round, so it passes false.
    pub release_active: bool,
    /// Run the round against this provider instead of the settings' active
    /// one (a workflow step with its own model). `None` is the chat's
    /// behaviour: the active provider.
    pub provider_override: Option<&'a str>,
    /// A continued reply's first round: its text joins the reply's cut-off
    /// block, with no break (`continue_reply::BlockJoin`). `None` otherwise.
    pub continuing: Option<&'a crate::continue_reply::Continuation>,
}

/// Whether a provider stream event shows the provider read the web itself:
/// sources, citations or a search count from its hosted search. Our own
/// `web_search` tool sends its sources while tools run, not in a round.
fn is_hosted_web_read(event: &ProviderEvent) -> bool {
    match event {
        ProviderEvent::SearchSources { .. } | ProviderEvent::Citation { .. } => true,
        ProviderEvent::SearchCost { tool_calls, .. } => *tool_calls > 0,
        _ => false,
    }
}

/// Outcome of a single provider streaming round.
/// Used by the agent loop to decide whether to execute tools and continue.
#[derive(Debug, Clone, Default)]
pub struct RoundOutcome {
    /// Tool calls that completed during this round (correlated from Start + Complete events).
    pub completed_tool_calls: Vec<CompletedToolCall>,
    /// True if the round ended with `MessageComplete` (not an error).
    pub finished_normally: bool,
    /// Error message if the round ended due to a provider error.
    pub error_message: Option<String>,
    /// Whether the round already sent a terminal `ProviderEvent::Error` on the
    /// channel.
    ///
    /// Only the mid-stream error path does. Every other way a round can fail —
    /// settings unreadable, unknown provider, adapter context (missing key),
    /// and `stream_chat` returning `Err`, which covers every HTTP >= 400 —
    /// returns before touching the channel. Pass L's exit-path table recorded
    /// them all as "the round already forwarded Error"; four of the five do
    /// not, and the loop suppressed the terminal event on that word, leaving
    /// the turn to hang with nothing sent at all. The loop reads this instead
    /// of assuming.
    pub error_forwarded: bool,
    /// Whether the round emitted any assistant text.
    ///
    /// The loop's "no runnable tool calls means the assistant answered" exit is
    /// only true when there *was* an answer. A round can finish normally, emit
    /// `stop`, and produce nothing at all — see
    /// [`round_produced_nothing`] — and without this the turn ends on a blank
    /// bubble that reports no error because, as far as every other signal goes,
    /// nothing went wrong.
    pub produced_text: bool,
    /// Provider usage (tokens, cost) reported for this round, if any.
    pub usage: Option<provider_core::schema::ProviderUsage>,
    /// The provider searched the web itself this round (its hosted search
    /// tool or web plugin): the reply may carry what a web page said.
    pub hosted_web: bool,
    /// The round's `MessageComplete`, withheld from the channel under
    /// [`CompletionDelivery::Deferred`]. Always `None` for `Immediate`.
    pub completion_event: Option<ProviderEvent>,
    /// Concatenated assistant text emitted this round. Continuation prompts
    /// use this instead of the full folded snapshot, which would re-inject
    /// earlier rounds after they share one persist identity.
    pub round_text: String,
    /// Concatenated reasoning emitted this round. The continuation carries it
    /// as a reasoning part, never as text: providers that take reasoning back
    /// (DeepSeek, which rejects a tool round without it) get it in their own
    /// field, and every other adapter leaves it out.
    pub round_reasoning: String,
    /// True when the round stopped because its cancel token fired (hard cancel
    /// or steer soft-interrupt). Not a provider error — the agent loop decides
    /// whether to end the turn or inject a steering message.
    pub aborted: bool,
    /// True when an event could not be delivered because the listener is gone
    /// (the window closed, or a headless caller stopped listening). Nothing
    /// more can be shown, so the loop must not start another round: it used to
    /// treat this like a steer and keep going until `max_steps`, sending a
    /// provider request every round.
    pub listener_closed: bool,
    /// True when the round's `MessageComplete` reported that the response
    /// stopped at its output-token limit.
    pub hit_output_limit: bool,
    /// The output limit the round ran under, when known (see
    /// [`provider_core::output_limits::effective_max_output_tokens`]).
    pub output_limit: Option<u32>,
    /// The provider error that ended the round, withheld from the channel under
    /// [`CompletionDelivery::Deferred`] so the loop can retry or report it.
    pub withheld_error: Option<provider_core::schema::ProviderError>,
}

/// Split completed tool calls into the ones this request declared and the ones
/// it did not.
///
/// Tool dispatch is by *name*, against a registry far broader than any single
/// turn's declarations, and nothing downstream re-checks. Two consequences:
///
///   - A provider-hosted tool call arrives as an ordinary `ToolCallComplete`.
///     OpenAI's hosted search reports `web_search`, colliding with the local
///     builtin of the same name — so the loop re-ran a search the provider had
///     already performed, then built a continuation carrying the *hosted*
///     call's id. The Responses API rejects that id, because it never issued a
///     function call for it, and the turn died there.
///   - A model naming any registered builtin would get it executed, whether or
///     not the turn ever offered it.
///
/// Declared tools are the only ones we asked for, so they are the only ones we
/// run. Continuations carry `tool_definitions` forward, so later rounds keep
/// the same set.
pub fn partition_declared_tool_calls(
    calls: Vec<CompletedToolCall>,
    declared: &[provider_core::schema::ToolDefinition],
) -> (Vec<CompletedToolCall>, Vec<CompletedToolCall>) {
    let names: std::collections::HashSet<&str> = declared.iter().map(|t| t.name.as_str()).collect();
    calls
        .into_iter()
        .partition(|call| names.contains(call.name.as_str()))
}

/// Whether a round that ended cleanly nonetheless produced nothing the user can
/// see: no assistant text, and no tool call this turn is allowed to run.
///
/// This is the shape a provider-hosted tool leaves behind. OpenAI's hosted web
/// search is reported as an ordinary `ToolCallComplete` named `web_search` —
/// a *record* that the provider already searched, not a request for us to search
/// — and the renderer never declares the local builtin of that name, so
/// [`partition_declared_tool_calls`] correctly refuses to run it. What is left
/// is a round with two searches, zero text, and an empty runnable list, which
/// the loop's next check reads as "the assistant produced a final answer" and
/// ends the turn on.
///
/// Observed: response ends `stop` after two `ws_…` search items with no message
/// item, and the user gets a search block, no answer, and no error. The failure
/// is worse than a crash because every signal says success.
///
/// `undeclared` is a parameter rather than an implementation detail because a
/// round that produced no text and asked for *nothing at all* is a different
/// (and much rarer) event than one whose entire output we discarded; only the
/// latter is worth explaining in the provider's terms.
pub fn round_produced_nothing(
    produced_text: bool,
    runnable: &[CompletedToolCall],
    undeclared: &[CompletedToolCall],
) -> bool {
    !produced_text && runnable.is_empty() && !undeclared.is_empty()
}

/// Add the browser's note (`browser::tools::system_note`) to the system
/// prompt of a request that declares browser tools: the read-only note, or
/// the acting one when it declares an action tool. Added once.
pub fn add_browser_system_note(request: &mut ProviderRequest) {
    use crate::browser::{act, tools};
    let names = || request.tool_definitions.iter().map(|d| d.name.as_str());
    if !names().any(tools::is_browser_tool) {
        return;
    }
    let mut markers = vec![crate::browser::BROWSER_TOOL.to_string()];
    if names().any(act::is_action_tool) {
        markers.push(crate::browser::BROWSER_ACT_TOOL.to_string());
    }
    let Some(note) = tools::system_note(&markers) else {
        return;
    };
    let mut system = request.system_prompt.take().unwrap_or_default();
    if !system.contains(tools::BROWSER_SYSTEM) {
        if !system.trim().is_empty() {
            system.push_str("\n\n");
        }
        system.push_str(&note);
    }
    request.system_prompt = Some(system);
}

/// Reads of one document per turn before further reads are answered instead
/// of run (see the loop in `run_agent_turn`).
const REPEAT_READ_LIMIT: usize = 3;
/// The answer to a read past [`REPEAT_READ_LIMIT`].
const REPEAT_READ_MESSAGE: &str = "You have already read this document several times this turn and have its \
     full content in the earlier read_document results. Do not read it again: make the change now with \
     patch_document (quoting the exact text to replace) or rewrite it with the edit_*_document tool.";

/// Shown when a round ends on a tool call whose name is not a tool name.
pub const MALFORMED_CALL_MESSAGE: &str = "The model's reply broke off in a malformed tool call, \
     so it stopped before finishing. Retry to get the rest.";

/// Whether `name` could be a tool name at all: letters, digits, `_`, `-`, `.`
/// and `:` (MCP tools are namespaced). Markup or whitespace means the model's
/// own call syntax leaked into the name.
pub fn is_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

/// The message shown when a turn ends having produced nothing.
///
/// Names the tools whose output was dropped, because "nothing happened" is not
/// actionable and "the provider ran web_search and then returned no answer" is.
pub fn empty_turn_message(undeclared: &[CompletedToolCall]) -> String {
    let mut names: Vec<&str> = undeclared.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let app_name = crate::brand::app_name();
    // The app's own document tools are offered only for document requests. A
    // model that calls one anyway (it saw it earlier in the chat) did not hit
    // a provider-hosted tool, and the web-search advice sent readers the wrong
    // way — say what actually happened.
    let app_tool = |n: &&str| {
        n.ends_with("_document")
            && (n.starts_with("write_") || n.starts_with("edit_") || *n == "patch_document")
    };
    if names.iter().all(app_tool) {
        return format!(
            "The model tried to use {} and then ended the turn without writing an answer. \
             {app_name} did not offer {} for this message, so nothing was written. \
             Ask again and say you want a document or a page — for example \"make this as an HTML page\".",
            names.join(", "),
            if names.len() == 1 { "that tool" } else { "those tools" },
        );
    }
    format!(
        "The model ran {} and then ended the turn without writing an answer. \
         {app_name} did not run {} — the provider reports it as one of its own hosted tools, \
         so its results stayed on the provider's side and never reached the model's next step. \
         Try turning off web search in Settings, or use a model whose hosted search returns an answer in the same turn.",
        names.join(", "),
        if names.len() == 1 { "it" } else { "them" },
    )
}

/// The terminal event the loop still owes after a round reported an error.
///
/// `None` when the round already forwarded a `ProviderEvent::Error` itself —
/// which only the mid-stream path does. The other four ways a round can fail
/// return before touching the channel, and Pass L's exit-path table recorded
/// all five as "already forwarded". Believing it meant the loop suppressed the
/// only terminal event and the turn ended having said nothing at all, leaving
/// the renderer waiting on a completion that was never coming.
pub fn terminal_event_for_round_error(
    request_id: &str,
    error_message: String,
    error_forwarded: bool,
) -> Option<ProviderEvent> {
    if error_forwarded {
        return None;
    }
    Some(ProviderEvent::Error {
        request_id: request_id.to_string(),
        error: provider_core::schema::ProviderError {
            provider_code: None,
            message: error_message,
            retryable: false,
        },
    })
}

/// Hard cap on successful `write_*_document` creates in a single agent turn.
/// Prevents create+search thrash from spawning dozens of duplicate artifacts
/// before `max_steps` fires.
pub const MAX_DOCUMENT_CREATES_PER_TURN: u32 = 2;

const PARALLEL_CREATE_REJECT: &str =
    "Only one new document per round. Use edit_*_document with the returned artifact_id to revise.";
const TURN_CREATE_CAP_REJECT: &str =
    "This turn already created the maximum number of documents. Use edit_*_document with an existing artifact_id, or stop.";

/// True when the tool name is a builtin `write_*_document` creator.
pub fn is_document_write_tool(name: &str) -> bool {
    name.starts_with("write_") && name.ends_with("_document")
}

/// True for the tools that write a document's content: `write_*_document`,
/// `edit_*_document` and `patch_document`. `export_document` only copies an
/// existing one to disk, and `read_document` changes nothing.
pub fn is_document_content_tool(name: &str) -> bool {
    ((name.starts_with("write_") || name.starts_with("edit_")) && name.ends_with("_document"))
        || name == agent_tools::PATCH_DOCUMENT_TOOL
}

/// True for the tools whose success is saved writing: document content tools,
/// the Writing draft tools that change a draft, and the Slides tools that
/// change a deck. A round that saves writing extends the turn's time limit, and
/// one marked `more_to_write` counts as a build in parts. Draft and deck tools
/// are never document content tools, so a round of them never ends the turn
/// early (see [`round_only_wrote_documents`]): the model writes a draft section
/// by section, or a deck slide by slide, and then replies. A deck build of a
/// dozen slides from a slow model outruns one window without this.
pub fn saves_writing(name: &str) -> bool {
    is_document_content_tool(name)
        || agent_tools::is_draft_write_tool(name)
        || agent_tools::is_deck_write_tool(name)
        || agent_tools::is_sheet_write_tool(name)
        || agent_tools::is_whiteboard_write_tool(name)
}

/// True when the model marked a document call as one step of a longer build
/// (`more_to_write: true`): a skeleton now, sections in later calls.
pub fn call_has_more_to_write(call: &CompletedToolCall) -> bool {
    call.arguments
        .get("more_to_write")
        .and_then(|v| v.as_bool())
        == Some(true)
}

/// A section placeholder left for a later call: `<!-- section: name -->`, or
/// inside `<style>`/`<script>`, where an HTML comment can't go,
/// `/* section: name */`.
static SECTION_PLACEHOLDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)(<!--|/\*)\s*section\s*:").expect("static regex")
});

/// True when a call saved a whole document that still has section
/// placeholders: a skeleton the model means to fill, whether or not it set
/// `more_to_write`. Patches carry only the changed text, so they are judged by
/// the flag alone.
pub fn call_leaves_placeholders(call: &CompletedToolCall) -> bool {
    [
        "html",
        "updated_html",
        "markdown",
        "updated_markdown",
        "text",
        "updated_text",
    ]
    .iter()
    .filter_map(|key| call.arguments.get(*key).and_then(|v| v.as_str()))
    .any(|content| SECTION_PLACEHOLDER.is_match(content))
}

/// True when a round did nothing but create documents, and every write
/// succeeded — the case where another provider round would only have the model
/// confirm what it wrote. Any failure, any other tool, or a write the model
/// will keep building (flagged, or a skeleton with placeholders) needs the
/// model again.
///
/// Edits (`edit_*_document`, `patch_document`) always need it too: a review
/// or a list of changes is done in passes, and ending on the first one dropped
/// the rest. Live, turns ended on "1/3 — Light theme. Updating the CSS…" and
/// "Applying the fixes in three passes — content first:" with the other
/// passes never made and no word that the turn had stopped.
pub fn round_only_wrote_documents(calls: &[CompletedToolCall], writes_succeeded: u32) -> bool {
    !calls.is_empty()
        && calls.iter().all(|call| {
            is_document_content_tool(&call.name)
                && call.name.starts_with("write_")
                && !call_has_more_to_write(call)
                && !call_leaves_placeholders(call)
        })
        && writes_succeeded as usize == calls.len()
}

/// What the model is told when a document call was cut off at the output limit
/// and the turn can still recover: nothing was saved, and how to write the
/// document in parts that each fit.
pub fn output_limit_recovery_message(call: &CompletedToolCall) -> String {
    let start = if call.name.starts_with("write_") {
        format!(
            "call {} again with a short skeleton — the full structure, with a placeholder \
             comment such as <!-- section: moons --> where each long section will go — \
             and more_to_write: true",
            call.name
        )
    } else {
        "save a short skeleton first — the full structure, with a placeholder comment such as \
         <!-- section: moons --> where each long section will go — with more_to_write: true"
            .to_string()
    };
    format!(
        "Cut off: this call reached the output limit before its arguments were finished, so \
         nothing was saved. Write the document in parts instead: {start}. Then replace the \
         placeholders with patch_document, one or two sections per call, setting more_to_write: \
         true on every call except the last."
    )
}

/// True when a tool call's arguments never became JSON: adapters complete a
/// call whose stream ended mid-argument as `{ "raw": "<partial text>" }`.
pub fn tool_call_arguments_cut_off(call: &CompletedToolCall) -> bool {
    call.arguments
        .as_object()
        .is_some_and(|args| args.len() == 1 && args.get("raw").is_some_and(|v| v.is_string()))
}

/// True when cut-off arguments are an unfinished prefix of JSON — the text
/// stops inside a value, as it does when output runs out — rather than JSON the
/// model finished but got wrong, which the tool should see and report.
pub fn tool_call_arguments_end_early(call: &CompletedToolCall) -> bool {
    let Some(raw) = call.arguments.get("raw").and_then(|v| v.as_str()) else {
        return false;
    };
    matches!(
        serde_json::from_str::<serde_json::Value>(raw),
        Err(e) if e.classify() == serde_json::error::Category::Eof
    )
}

/// True when a round's reported output tokens reached the output limit it ran
/// under. `false` when either number is unknown.
pub fn reached_output_limit(
    usage: Option<&provider_core::schema::ProviderUsage>,
    limit: Option<u32>,
) -> bool {
    match (usage.and_then(|u| u.output_tokens), limit) {
        (Some(used), Some(limit)) => used >= u64::from(limit),
        _ => false,
    }
}

/// The document title from a write's partial arguments, when the model got as
/// far as writing one.
fn partial_document_title(call: &CompletedToolCall) -> Option<String> {
    let raw = call.arguments.get("raw")?.as_str()?;
    let key = "\"title\"";
    let after = raw[raw.find(key)? + key.len()..].trim_start();
    let value = after.strip_prefix(':')?.trim_start();
    if !value.starts_with('"') {
        return None;
    }
    let mut escaped = false;
    for (i, byte) in value.bytes().enumerate().skip(1) {
        match byte {
            b'\\' if !escaped => escaped = true,
            b'"' if !escaped => {
                return serde_json::from_str::<String>(&value[..=i])
                    .ok()
                    .map(|title| title.trim().to_string())
                    .filter(|title| !title.is_empty());
            }
            _ => escaped = false,
        }
    }
    None
}

/// "output limit (64,000 tokens)", or "output limit" when the number is unknown.
fn output_limit_phrase(limit: Option<u32>) -> String {
    match limit {
        Some(n) => {
            let digits = n.to_string();
            let mut grouped = String::new();
            for (i, ch) in digits.chars().enumerate() {
                if i > 0 && (digits.len() - i) % 3 == 0 {
                    grouped.push(',');
                }
                grouped.push(ch);
            }
            format!("output limit ({grouped} tokens)")
        }
        None => "output limit".to_string(),
    }
}

const RAISE_OUTPUT_LIMIT_HINT: &str =
    "Raise Max tokens in Settings → Chat defaults → Model parameters";

/// The error for a round that ran out of output tokens part-way through a tool
/// call. Without it the call reached the tool as unreadable arguments, the
/// model was told "missing field html", and the partial document was lost
/// with no mention of why.
pub fn output_limit_cut_off_message(call: &CompletedToolCall, limit: Option<u32>) -> String {
    let limit = output_limit_phrase(limit);
    if is_document_content_tool(&call.name) {
        let what = match partial_document_title(call) {
            Some(title) => format!("“{title}”"),
            None => "the document".to_string(),
        };
        format!(
            "The model reached its {limit} while writing {what}, so the document was cut off and not saved. \
             {RAISE_OUTPUT_LIMIT_HINT}, or ask for a shorter document."
        )
    } else {
        format!(
            "The model reached its {limit} while writing the input for {}, so it was not run. \
             {RAISE_OUTPUT_LIMIT_HINT}.",
            call.name
        )
    }
}

/// The error for a round that spent its whole output limit without writing an
/// answer or a tool call — typically all of it on reasoning, which counts
/// toward the limit.
pub fn output_limit_empty_message(limit: Option<u32>) -> String {
    format!(
        "The model used its whole {} on reasoning before writing an answer, even when asked to \
         think less. {RAISE_OUTPUT_LIMIT_HINT}, or clear it to use the model's own limit.",
        output_limit_phrase(limit)
    )
}

/// `provider_code` of the error for a stream the provider (or the transport)
/// ended because nothing arrived, on a turn that writes documents.
pub const IDLE_TIMEOUT_CODE: &str = "idle_timeout";

/// Added to the developer prompt when a document turn's stream went idle, for
/// the one retry.
const BUILD_IN_PARTS_AFTER_TIMEOUT: &str = "The previous attempt timed out: the provider \
     ended the response because nothing arrived for too long while a long tool call was being \
     written. Write the document in parts instead, so each call is short: first the full \
     structure with a placeholder comment such as <!-- section: moons --> where each long \
     section goes, with more_to_write: true; then replace the placeholders with patch_document, \
     one or two sections per call, with more_to_write: true on every call but the last.";

/// True for an error that means the stream went silent until something gave
/// up: OpenRouter's "Upstream idle timeout exceeded", or the transport's own
/// "the provider sent nothing for 120s".
pub fn is_idle_timeout(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("idle timeout") || message.contains("sent nothing for")
}

/// The idle-timeout error in the reader's terms, keeping the provider's own
/// words at the end for anyone matching them against provider docs.
pub fn idle_timeout_message(original: &str) -> String {
    format!(
        "The provider stopped waiting while the model wrote a long piece in one go — nothing \
         arrived for about two minutes, even after retrying in parts. Try again, or ask for a \
         shorter document. ({original})"
    )
}

/// `provider_code` of the error for a tool call cut off at the output limit, and
/// of the error for a round whose reasoning used the whole limit.
pub const OUTPUT_LIMIT_CODE: &str = "output_limit";
pub const OUTPUT_LIMIT_REASONING_CODE: &str = "output_limit_reasoning";

/// How far past the configured turn time limit saved progress can carry a
/// turn, as a multiple of the limit.
pub const TURN_PROGRESS_CEILING_FACTOR: u32 = 3;

/// `provider_code` of the error that ends a turn at its time limit, and of the
/// variant for a document still being built in parts.
pub const TURN_TIME_LIMIT_CODE: &str = "turn_time_limit";
pub const TURN_TIME_LIMIT_BUILDING_CODE: &str = "turn_time_limit_building";

/// How long a streamed delta may wait to be saved.
///
/// Every event used to be saved in its own transaction before the UI saw it.
/// Replaying a recorded 28 kB turn without delays, that capped the stream at
/// ~400 events/s, and each save got slower as the message grew (1.6 ms per
/// delta at the start, 3.3 ms by the end) because appending a delta rewrites
/// the whole part. Deltas now reach the UI at once and are saved in batches;
/// a crash loses at most this much of the text that was on screen.
const DELTA_FLUSH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);
/// Flush sooner than the interval once this many deltas are waiting.
const DELTA_FLUSH_MAX: usize = 512;

/// Streamed deltas waiting to be saved, oldest first. Anything that is not a
/// delta is saved together with them, in order, before it is forwarded — so
/// by the time the UI sees a completion, error or tool call, the log and the
/// view already hold everything before it.
#[derive(Default)]
struct DeltaBuffer {
    events: Vec<ProviderEvent>,
    oldest: Option<tokio::time::Instant>,
}

impl DeltaBuffer {
    fn is_delta(event: &ProviderEvent) -> bool {
        matches!(
            event,
            ProviderEvent::ContentDelta { .. }
                | ProviderEvent::ReasoningDelta { .. }
                | ProviderEvent::ToolCallDelta { .. }
        )
    }

    fn push(&mut self, event: &ProviderEvent) {
        self.oldest.get_or_insert_with(tokio::time::Instant::now);
        self.events.push(event.clone());
    }

    /// When the oldest waiting delta is due, if any are waiting.
    fn deadline(&self) -> Option<tokio::time::Instant> {
        self.oldest.map(|t| t + DELTA_FLUSH_INTERVAL)
    }

    fn due(&self) -> bool {
        self.events.len() >= DELTA_FLUSH_MAX
            || self
                .deadline()
                .is_some_and(|d| tokio::time::Instant::now() >= d)
    }

    /// Save everything waiting, then `then` if given, in one transaction.
    async fn flush(
        &mut self,
        pool: &sqlx::SqlitePool,
        conversation_id: &str,
        request_id: &str,
        then: Option<&ProviderEvent>,
    ) {
        if let Some(event) = then {
            self.events.push(event.clone());
        }
        self.oldest = None;
        if self.events.is_empty() {
            return;
        }
        let events = std::mem::take(&mut self.events);
        if let Err(e) =
            event_log::append_and_apply_batch(pool, conversation_id, request_id, &events).await
        {
            warn!(request_id = %request_id, error = %e, "failed to persist stream events");
        }
    }
}

/// Continuations a draft turn may add beyond one per outline section.
const DRAFT_CONTINUATION_SLACK: usize = 2;

/// The section a draft turn should write next when the model stopped talking,
/// or `None` when the turn should end: the draft is not in its draft stage,
/// every outline section has content, or the turn already used its
/// `outline.len() + 2` continuations.
pub fn next_draft_section(
    stage: provider_core::schema::DraftStage,
    outline: &[provider_core::schema::OutlineSection],
    markdown: &str,
    continuations_used: usize,
) -> Option<String> {
    if stage != provider_core::schema::DraftStage::Draft
        || continuations_used >= outline.len() + DRAFT_CONTINUATION_SLACK
    {
        return None;
    }
    let headings: Vec<String> = outline.iter().map(|s| s.heading.clone()).collect();
    crate::draft_blocks::unwritten_sections(markdown, &headings)
        .into_iter()
        .next()
}

/// The first section of a draft nobody has started: in its draft stage, with
/// an outline and not one section written. A draft turn that ends there
/// without writing anything gets one more round (see
/// [`draft_start_message`]); `None` once that round was used or anything is
/// written. Models (GLM 5.3 Flash, 2026-10-18) answered "approve outline"
/// with "First section written…" and no `write_section` call, which left an
/// empty draft and a finished turn.
pub fn unstarted_draft_section(
    stage: provider_core::schema::DraftStage,
    outline: &[provider_core::schema::OutlineSection],
    markdown: &str,
    continuations_used: usize,
) -> Option<String> {
    if stage != provider_core::schema::DraftStage::Draft || continuations_used > 0 {
        return None;
    }
    let headings: Vec<String> = outline.iter().map(|s| s.heading.clone()).collect();
    let unwritten = crate::draft_blocks::unwritten_sections(markdown, &headings);
    let named = headings.iter().filter(|h| !h.trim().is_empty()).count();
    (named > 0 && unwritten.len() == named)
        .then(|| unwritten.into_iter().next())
        .flatten()
}

/// Whether `request` asks to continue a cut-off reply.
pub fn wants_continuation(request: &ProviderRequest) -> bool {
    request
        .continue_message_id
        .as_deref()
        .is_some_and(|id| !id.trim().is_empty())
}

/// Open a continued reply again: the app's request is added to `request`
/// (call after its messages are saved: this one must never be), and the
/// marker is saved with the turn (the view and the fold both reopen it) and
/// sent, so the live view does too. A boxed future from a plain function,
/// like `StreamManager::begin_continuation`.
fn reopen_continued_reply<'a>(
    state: &'a AppState,
    request: &'a mut ProviderRequest,
    continuation: &'a crate::continue_reply::Continuation,
    channel: &'a EventSink<ProviderEvent>,
) -> futures::future::BoxFuture<'a, Result<(), String>> {
    Box::pin(async move {
        crate::continue_reply::push_nudge(request, continuation);
        let marker = crate::continue_reply::marker(&request.request_id);
        crate::db::repository::event_log::append_and_apply_batch(
            &state.db,
            &request.conversation_id,
            &request.request_id,
            std::slice::from_ref(&marker),
        )
        .await
        .map_err(|e| e.to_string())?;
        let _ = channel.send(marker);
        Ok(())
    })
}

/// The rewriter for a continued reply's round (`None` for any other round),
/// its new parts placed after the reply's. A boxed future, like
/// `reopen_continued_reply`.
fn block_join_for<'a>(
    pool: &'a sqlx::SqlitePool,
    persist_request_id: &'a str,
    continuing: Option<&'a crate::continue_reply::Continuation>,
) -> futures::future::BoxFuture<'a, Option<Box<crate::continue_reply::BlockJoin>>> {
    Box::pin(async move {
        let continuation = continuing?;
        let next_index = messages::next_part_index(pool, persist_request_id)
            .await
            .unwrap_or(0);
        Some(Box::new(crate::continue_reply::BlockJoin::new(
            continuation.join_block_id.clone(),
            next_index,
            continuation.tail.clone(),
        )))
    })
}

/// The message that asks the model for the next section of a draft.
pub fn draft_continuation_message(heading: &str) -> String {
    format!("Next: write the section \"{heading}\" with write_section.")
}

/// The mark at the start of a message the app sent for the user (U+2063
/// INVISIBLE SEPARATOR; `appPrompt.ts` in the renderer).
pub const APP_PROMPT_MARK: char = '\u{2063}';

/// The text of the request's latest user message.
pub fn last_user_text(request: &ProviderRequest) -> String {
    request
        .messages
        .iter()
        .rev()
        .find(|m| m.role == MessageRole::User)
        .map(|m| {
            m.parts
                .iter()
                .filter(|p| p.kind == MessagePartKind::Text)
                .filter_map(|p| p.content.as_deref())
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

/// The message after a draft turn that wrote nothing: saying a section is
/// written does not write it.
pub fn draft_start_message(heading: &str) -> String {
    format!(
        "Nothing has been saved to the draft yet: a section exists only once write_section saves it. Write the section \"{heading}\" with write_section."
    )
}

/// Append the model's closing text (if any) and the app's request for the next
/// section to the turn's request. The request is not saved as a chat message:
/// it is the app talking to the model, not the user.
pub fn push_draft_continuation(request: &mut ProviderRequest, round_text: &str, text: &str) {
    let now = crate::time::now_iso8601();
    let conversation_id = request.conversation_id.clone();
    let text_message = |role: MessageRole, content: &str, metadata: Option<serde_json::Value>| {
        let id = Uuid::new_v4().to_string();
        Message {
            id: id.clone(),
            conversation_id: conversation_id.clone(),
            role,
            author_label: None,
            provider_message_id: None,
            request_id: None,
            interrupted_at: None,
            metadata,
            parts: vec![MessagePart {
                id: format!("{id}/text"),
                message_id: id,
                index: 0,
                kind: MessagePartKind::Text,
                content: Some(content.to_string()),
                mime_type: None,
                tool_call_id: None,
                artifact_id: None,
                attachment_id: None,
                blob_ref: None,
                metadata: None,
                created_at: now.clone(),
            }],
            created_at: now.clone(),
        }
    };
    if !round_text.trim().is_empty() {
        let message = text_message(MessageRole::Assistant, round_text, None);
        request.messages.push(message);
    }
    let message = text_message(
        MessageRole::User,
        text,
        Some(serde_json::json!({ "draftContinuation": true })),
    );
    request.messages.push(message);
    request.request_id = Uuid::new_v4().to_string();
}

/// The turn time limit, measured from the last saved progress rather than from
/// the start of the turn.
///
/// A document built in parts is several provider rounds — the live build of a
/// 59 kB guide took 400s against a 300s limit — and each round that saves a
/// document extends the deadline to one full window from then. A turn that
/// stops saving anything still ends one window after its last progress, and no
/// turn runs past [`TURN_PROGRESS_CEILING_FACTOR`] times the limit.
#[derive(Debug, Clone, Copy)]
pub struct TurnDeadline {
    window: std::time::Duration,
    deadline: tokio::time::Instant,
    ceiling: tokio::time::Instant,
}

impl TurnDeadline {
    pub fn new(now: tokio::time::Instant, window: std::time::Duration) -> Self {
        Self {
            window,
            deadline: now + window,
            ceiling: now + window * TURN_PROGRESS_CEILING_FACTOR,
        }
    }

    /// Saved progress: the turn may run one more window from `now`, up to the
    /// ceiling. Never moves the deadline earlier.
    pub fn record_progress(&mut self, now: tokio::time::Instant) {
        self.deadline = self.deadline.max((now + self.window).min(self.ceiling));
    }

    /// Time the turn spent waiting for the user (a tool approval or an
    /// `ask_user` form) is not the agent's time: push the deadline and the
    /// ceiling out by it.
    pub fn pause(&mut self, waited: std::time::Duration) {
        self.deadline += waited;
        self.ceiling += waited;
    }

    pub fn expired(&self, now: tokio::time::Instant) -> bool {
        now > self.deadline
    }
}

/// The error that ends a turn at its time limit. While a document is being
/// built in parts it says the document is saved as far as it got, so the
/// renderer can offer to continue building it.
pub fn turn_time_limit_error(
    wall_clock_secs: u32,
    building_document: bool,
) -> provider_core::schema::ProviderError {
    // Reached only between steps: the step in progress was allowed to finish
    // (and its tools to run), so say that rather than implying work was cut off.
    let (code, message) = if building_document {
        (
            TURN_TIME_LIMIT_BUILDING_CODE,
            format!(
                "The turn reached its time limit while the document was still being built. \
                 It is saved as far as it got; continue building it, or raise the limit \
                 ({wall_clock_secs}s) in Settings → Chat defaults → Turn time limit."
            ),
        )
    } else {
        (
            TURN_TIME_LIMIT_CODE,
            format!(
                "Agent turn reached its time limit ({wall_clock_secs}s). The step in progress finished, but no further steps were started. Increase the limit in Settings → Chat defaults → Turn time limit."
            ),
        )
    };
    provider_core::schema::ProviderError {
        provider_code: Some(code.to_string()),
        message,
        retryable: false,
    }
}

/// What executing one round's tool calls produced.
#[derive(Debug, Default, Clone)]
pub struct ToolRoundTally {
    /// New documents created this round.
    pub documents_created: u32,
    /// `write_*_document` / `edit_*_document` calls that succeeded this round.
    pub document_writes_succeeded: u32,
    /// Calls answered with a per-turn web cap refusal instead of running.
    pub web_cap_refusals: u32,
    /// `write_section` calls that succeeded this round.
    pub sections_written: u32,
    /// Connector tools `search_tools` found this round, to declare from the
    /// next round on (see [`load_found_tools`]).
    pub found_tools: Vec<provider_core::schema::ToolDefinition>,
}

/// Declare the connector tools `search_tools` found, so the rest of the turn
/// can call them: [`partition_declared_tool_calls`] runs only declared tools,
/// and a deferred tool no search found stays undeclared. Already declared
/// ones are not added twice. Nothing carries over to the next turn: each turn
/// starts from the tools the chat offers.
pub fn load_found_tools(
    declared: &mut Vec<provider_core::schema::ToolDefinition>,
    found: Vec<provider_core::schema::ToolDefinition>,
) {
    for def in found {
        if !declared.iter().any(|d| d.name == def.name) {
            declared.push(def);
        }
    }
}

/// True when a `write_*` call is asking to create a new document (no usable
/// `artifact_id`). Writes that pass an id are upserts and are not coalesced.
pub fn is_new_document_create(call: &CompletedToolCall) -> bool {
    if !is_document_write_tool(&call.name) {
        return false;
    }
    match call.arguments.get("artifact_id") {
        None => true,
        Some(value) if value.is_null() => true,
        Some(value) => value.as_str().map(|s| s.trim().is_empty()).unwrap_or(true),
    }
}

/// Whether a completed tool output reports a newly created document artifact.
pub fn tool_output_created_document(output: &serde_json::Value) -> bool {
    output
        .get("created")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Decision for one tool call under document-create clamps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateClampAction {
    Run,
    RejectParallel,
    RejectTurnCap,
}

impl CreateClampAction {
    pub fn reject_message(&self) -> Option<&'static str> {
        match self {
            Self::Run => None,
            Self::RejectParallel => Some(PARALLEL_CREATE_REJECT),
            Self::RejectTurnCap => Some(TURN_CREATE_CAP_REJECT),
        }
    }
}

/// Plan create clamps for a round: at most one new `write_*` create per round,
/// and no creates once [`MAX_DOCUMENT_CREATES_PER_TURN`] successful creates
/// have already landed this turn.
pub fn classify_document_create_clamps(
    calls: &[CompletedToolCall],
    successful_creates_so_far: u32,
) -> Vec<CreateClampAction> {
    let mut actions = Vec::with_capacity(calls.len());
    let mut create_reserved = 0u32;
    for call in calls {
        if !is_new_document_create(call) {
            actions.push(CreateClampAction::Run);
            continue;
        }
        if create_reserved >= 1 {
            actions.push(CreateClampAction::RejectParallel);
            continue;
        }
        if successful_creates_so_far + create_reserved >= MAX_DOCUMENT_CREATES_PER_TURN {
            actions.push(CreateClampAction::RejectTurnCap);
            continue;
        }
        actions.push(CreateClampAction::Run);
        create_reserved += 1;
    }
    actions
}

/// After the first successful document create, later rounds must not offer
/// `write_*` again — only edit/export/utilities (and any connector tools).
pub fn narrow_tools_after_document_create(
    defs: &[provider_core::schema::ToolDefinition],
) -> Vec<provider_core::schema::ToolDefinition> {
    defs.iter()
        .filter(|t| !is_document_write_tool(&t.name))
        .cloned()
        .collect()
}

/// Local `web_search` calls per agent turn with DuckDuckGo. Its Instant Answer
/// is empty for most queries, and empty results train a model to binge-retry
/// until `max_steps` kills the turn with no answer.
pub const MAX_WEB_SEARCH_PER_TURN: u32 = 3;
/// Local `web_search` calls per agent turn with a backend that returns real
/// results (Exa, Tavily, Brave, SearXNG). Live, a question comparing renting a
/// house against buying a condo in two cities needed more than three.
pub const MAX_WEB_SEARCH_PER_TURN_FULL: u32 = 8;
/// `web_fetch` calls per agent turn. A front page and the stories or threads
/// it links to ("read the main stories on Hacker News") needs about a dozen.
pub const MAX_WEB_FETCH_PER_TURN: u32 = 12;
/// Rounds in a row whose every call was refused by a web cap before the turn
/// ends with an error. The refusal tells the model to answer; one that keeps
/// asking anyway would otherwise run to `max_steps`.
pub const MAX_WEB_CAP_ONLY_ROUNDS: u32 = 2;

/// The per-turn `web_search` cap for the configured local backend.
pub fn max_web_searches_per_turn(backend: provider_core::schema::LocalSearchBackend) -> u32 {
    match backend {
        provider_core::schema::LocalSearchBackend::Duckduckgo => MAX_WEB_SEARCH_PER_TURN,
        _ => MAX_WEB_SEARCH_PER_TURN_FULL,
    }
}

const WEB_SEARCH_CAP_REJECT: &str =
    "This turn already used the maximum number of web_search calls. Answer with the results you have (or say search could not cover this query). Do not call web_search again.";
const WEB_FETCH_CAP_REJECT: &str =
    "This turn already read the maximum number of pages with web_fetch. Finish the task with the pages you have read. Do not call web_fetch again.";

/// Plan web-tool clamps for a round: at most `search_cap` `web_search` (see
/// [`max_web_searches_per_turn`]) and [`MAX_WEB_FETCH_PER_TURN`] `web_fetch`
/// executions this turn (including prior rounds).
///
/// Returns one optional reject message per call (`None` = run). Non-web tools
/// always run (from this classifier's perspective).
pub fn classify_web_tool_clamps(
    calls: &[CompletedToolCall],
    web_search_so_far: u32,
    web_fetch_so_far: u32,
    search_cap: u32,
) -> Vec<Option<&'static str>> {
    let mut out = Vec::with_capacity(calls.len());
    let mut search_reserved = 0u32;
    let mut fetch_reserved = 0u32;
    for call in calls {
        let name = if call.name.trim().is_empty() {
            call.tool_id.as_deref().unwrap_or("")
        } else {
            call.name.as_str()
        };
        match name {
            agent_tools::WEB_SEARCH_TOOL => {
                if web_search_so_far + search_reserved >= search_cap {
                    out.push(Some(WEB_SEARCH_CAP_REJECT));
                } else {
                    out.push(None);
                    search_reserved += 1;
                }
            }
            agent_tools::WEB_FETCH_TOOL => {
                if web_fetch_so_far + fetch_reserved >= MAX_WEB_FETCH_PER_TURN {
                    out.push(Some(WEB_FETCH_CAP_REJECT));
                } else {
                    out.push(None);
                    fetch_reserved += 1;
                }
            }
            _ => out.push(None),
        }
    }
    out
}

/// The error a turn ends on when the model keeps calling a web tool after its
/// per-turn cap ([`MAX_WEB_CAP_ONLY_ROUNDS`] rounds of nothing but refusals).
pub fn web_cap_stalled_message(search_cap: u32) -> String {
    format!(
        "The model kept asking to search or read pages after this turn's limit of {search_cap} searches and {MAX_WEB_FETCH_PER_TURN} pages, so {} stopped it before it answered. Retry, or ask it to answer from what it has found.",
        crate::brand::app_name()
    )
}

/// Web results as `SearchSources` items (`title`, `url`) for the Sources view.
/// Reads the `results` array of a local `web_search` tool output; anything
/// without an http(s) URL is skipped.
pub fn local_search_sources(output: &serde_json::Value) -> Vec<serde_json::Value> {
    output
        .get("results")
        .and_then(|r| r.as_array())
        .map(|results| {
            results
                .iter()
                .filter_map(|r| {
                    let url = r.get("url")?.as_str()?.trim();
                    if !(url.starts_with("https://") || url.starts_with("http://")) {
                        return None;
                    }
                    let title = r.get("title").and_then(|t| t.as_str()).unwrap_or("").trim();
                    Some(serde_json::json!({ "title": title, "url": url }))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A tool call that was requested by the provider and is ready for execution.
#[derive(Debug, Clone)]
pub struct CompletedToolCall {
    pub tool_call_id: String,
    /// Optional tool identifier from the provider (used for routing in some flows).
    pub tool_id: Option<String>,
    /// Tool name as declared in the provider's tool catalog.
    pub name: String,
    /// Arguments object for the tool invocation.
    pub arguments: serde_json::Value,
}

/// The tool a call names: its name, or its tool id when the name is empty.
fn called_tool_name(call: &CompletedToolCall) -> String {
    if call.name.trim().is_empty() {
        call.tool_id.clone().unwrap_or_default()
    } else {
        call.name.clone()
    }
}

/// A hand-off that ran before its round's calls were recorded: the result
/// for the model and how long it waited.
type HandedOut = (Result<serde_json::Value, String>, std::time::Duration);

/// What [`hand_out`] runs a round's hand-offs with.
struct HandOut<'h> {
    handoff: Option<&'h crate::agents::handoff::ChatHandoff<'h>>,
    step_tools: Option<&'h dyn StepTools>,
    provider_channel: Option<&'h EventSink<ProviderEvent>>,
    request_id: &'h str,
    cancel: &'h CancellationToken,
    user_wait_ms: &'h std::sync::atomic::AtomicU64,
    /// Most helpers at work at once (`AgentGuardrails::parallel_helpers`).
    at_once: usize,
}

/// Run the hand-offs among `calls` (not `refused`): side by side, at most
/// `at_once` at a time, then the helpers that act outside one by one, in call
/// order, unless they may work alongside others. Their results by index. The
/// lead's wait is the batch's time, not the sum of the helpers'.
async fn hand_out(
    calls: &[CompletedToolCall],
    refused: &[bool],
    with: HandOut<'_>,
) -> HashMap<usize, HandedOut> {
    let HandOut {
        handoff,
        step_tools,
        provider_channel,
        request_id,
        cancel,
        user_wait_ms,
        at_once,
    } = with;
    let mut together = Vec::new();
    let mut alone = Vec::new();
    for (idx, call) in calls.iter().enumerate() {
        if refused.get(idx).copied().unwrap_or(true) {
            continue;
        }
        let tool_name = called_tool_name(call);
        let runs_alone = match (handoff.filter(|h| h.offers(&tool_name)), step_tools) {
            // Boxed, so this future stays small (see the caller).
            (Some(handoff), _) => Box::pin(handoff.runs_alone(&tool_name)).await,
            (None, Some(step_tools)) if step_tools.is_helper(&tool_name) => {
                step_tools.helper_runs_alone(&tool_name).await
            }
            _ => continue,
        };
        if runs_alone {
            alone.push(idx);
        } else {
            together.push(idx);
        }
    }
    let hand_off = |idx: usize| {
        let call = &calls[idx];
        async move {
            let tool_name = called_tool_name(call);
            if let Some(ch) = provider_channel {
                let _ = ch.send(ProviderEvent::ToolExecutionStarted {
                    request_id: request_id.to_string(),
                    tool_call_id: call.tool_call_id.clone(),
                    tool_name: tool_name.clone(),
                });
            }
            if let Some(step_tools) = step_tools {
                step_tools.observe(&tool_name);
            }
            let done = match (handoff.filter(|h| h.offers(&tool_name)), step_tools) {
                (Some(handoff), _) => {
                    handoff
                        .call(&tool_name, &call.tool_call_id, &call.arguments, cancel)
                        .await
                }
                (None, Some(step_tools)) => step_tools.call(&tool_name, &call.arguments).await,
                (None, None) => (
                    Err("That agent isn't available.".to_string()),
                    std::time::Duration::ZERO,
                ),
            };
            (idx, done)
        }
    };
    let mut out = HashMap::new();
    if !together.is_empty() {
        let started = std::time::Instant::now();
        let mut running =
            futures::stream::iter(together.into_iter().map(&hand_off)).buffer_unordered(at_once);
        while let Some((idx, done)) = running.next().await {
            out.insert(idx, done);
        }
        user_wait_ms.fetch_add(
            started.elapsed().as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    for idx in alone {
        if cancel.is_cancelled() {
            break;
        }
        let (idx, done) = hand_off(idx).await;
        user_wait_ms.fetch_add(
            done.1.as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        out.insert(idx, done);
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamHandle {
    pub request_id: String,
}

pub(crate) struct ActiveStream {
    pub(crate) cancel: CancellationToken,
    /// Soft interrupt channel for steer (t1-2). Hard cancel uses `cancel`.
    pub(crate) steer_tx: tokio::sync::mpsc::UnboundedSender<String>,
    /// The conversation the stream answers in, so a view that lost the
    /// request id (a reloaded window) can find and stop it.
    pub(crate) conversation_id: Option<String>,
}

/// Most live output a command sends to its row; the result has the rest.
const LIVE_OUTPUT_MAX: usize = 256 * 1024;
/// Live output is sent in pieces at most this often (or once 4 kB wait).
const LIVE_OUTPUT_EVERY: std::time::Duration = std::time::Duration::from_millis(150);

/// A running command's output on its way to the tool row, in pieces.
struct LiveOutput {
    channel: EventSink<ProviderEvent>,
    request_id: String,
    tool_call_id: String,
    state: std::sync::Mutex<LiveOutputState>,
}

struct LiveOutputState {
    /// Bytes not sent yet (may end inside a UTF-8 character).
    waiting: Vec<u8>,
    last_sent: std::time::Instant,
    sent: usize,
}

/// Live output for `tool_call_id`, when there's somewhere to show it.
fn live_output(
    channel: Option<EventSink<ProviderEvent>>,
    request_id: &str,
    tool_call_id: &str,
) -> Option<Arc<LiveOutput>> {
    Some(Arc::new(LiveOutput {
        channel: channel?,
        request_id: request_id.to_string(),
        tool_call_id: tool_call_id.to_string(),
        state: std::sync::Mutex::new(LiveOutputState {
            waiting: Vec::new(),
            last_sent: std::time::Instant::now(),
            sent: 0,
        }),
    }))
}

impl LiveOutput {
    fn sink(self: &Arc<Self>) -> crate::chat_shell::OnOutput {
        let this = self.clone();
        Arc::new(move |bytes: &[u8]| this.push(bytes))
    }

    fn push(&self, bytes: &[u8]) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.sent >= LIVE_OUTPUT_MAX {
            return;
        }
        state.waiting.extend_from_slice(bytes);
        if state.waiting.len() >= 4096 || state.last_sent.elapsed() >= LIVE_OUTPUT_EVERY {
            self.send(&mut state, false);
        }
    }

    /// Send whatever is left (the command ended).
    fn flush(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.send(&mut state, true);
    }

    fn send(&self, state: &mut LiveOutputState, all: bool) {
        // Hold back a character cut in half, unless this is the end.
        let complete = match std::str::from_utf8(&state.waiting) {
            Ok(_) => state.waiting.len(),
            Err(e) if e.error_len().is_none() && !all => e.valid_up_to(),
            Err(_) => state.waiting.len(),
        };
        if complete == 0 {
            return;
        }
        let rest = state.waiting.split_off(complete);
        let piece = std::mem::replace(&mut state.waiting, rest);
        let mut text = String::from_utf8_lossy(&piece).into_owned();
        let room = LIVE_OUTPUT_MAX.saturating_sub(state.sent);
        if text.len() > room {
            let mut cut = room;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        state.sent += text.len();
        state.last_sent = std::time::Instant::now();
        if !text.is_empty() {
            let _ = self.channel.send(ProviderEvent::CommandOutput {
                request_id: self.request_id.clone(),
                tool_call_id: self.tool_call_id.clone(),
                text,
            });
        }
    }
}

/// What a chat browser call needs to put a card or question to the user.
struct BrowserPromptCtx<'a> {
    prompts: &'a crate::browser::chat::BrowserPrompts,
    request_id: &'a str,
    tool_call_id: &'a str,
    /// The call's tool and arguments, kept with the prompt so a window that
    /// reloads can draw the row again.
    call: Option<(&'a str, &'a serde_json::Value)>,
    channel: Option<&'a EventSink<ProviderEvent>>,
    cancel: &'a CancellationToken,
    user_wait_ms: &'a std::sync::atomic::AtomicU64,
}

impl BrowserPromptCtx<'_> {
    /// Show `event` and wait for the answer. Nowhere to show it, a steer or
    /// Stop: [`crate::browser::chat::PromptAnswer::Declined`].
    async fn wait(
        &self,
        kind: crate::browser::chat::PromptKind,
        event: ProviderEvent,
    ) -> crate::browser::chat::PromptAnswer {
        use crate::browser::chat::PromptAnswer;
        let Some(channel) = self.channel else {
            return PromptAnswer::Declined;
        };
        if self.cancel.is_cancelled() {
            return PromptAnswer::Declined;
        }
        let rx = self.prompts.open(self.tool_call_id, self.request_id, kind);
        if let Some((tool_name, arguments)) = self.call {
            self.prompts.show(
                self.tool_call_id,
                crate::browser::chat::ShownPrompt {
                    tool_call_id: self.tool_call_id.to_string(),
                    tool_name: tool_name.to_string(),
                    arguments: arguments.clone(),
                    event: event.clone(),
                },
            );
        }
        // Resolved however the wait ends: answered, declined, or the call
        // dropped (a steer during the tool round drops it).
        let _shown = BrowserPromptShown {
            prompts: self.prompts,
            request_id: self.request_id,
            tool_call_id: self.tool_call_id,
            channel,
        };
        let _ = channel.send(event);
        let since = std::time::Instant::now();
        let answer = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => PromptAnswer::Declined,
            answer = rx => answer.unwrap_or(PromptAnswer::Declined),
        };
        self.user_wait_ms.fetch_add(
            since.elapsed().as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        answer
    }
}

/// A browser card or question on show: when dropped, it is forgotten and the
/// UI is told to remove it.
struct BrowserPromptShown<'a> {
    prompts: &'a crate::browser::chat::BrowserPrompts,
    request_id: &'a str,
    tool_call_id: &'a str,
    channel: &'a EventSink<ProviderEvent>,
}

impl Drop for BrowserPromptShown<'_> {
    fn drop(&mut self) {
        self.prompts.forget(self.tool_call_id);
        let _ = self.channel.send(ProviderEvent::BrowserPromptResolved {
            request_id: self.request_id.to_string(),
            tool_call_id: self.tool_call_id.to_string(),
        });
    }
}

/// An `ask_user` form the turn is waiting on.
struct PendingAskUser {
    tx: tokio::sync::oneshot::Sender<serde_json::Value>,
    form: AskUserForm,
}

/// A question a running turn has put to the user and not yet had answered.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AskUserForm {
    pub request_id: String,
    pub tool_call_id: String,
    pub title: String,
    pub fields: Vec<AskUserField>,
}

/// A conversation's running stream, as [`StreamManager::active_turn`] reports it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTurn {
    pub request_id: String,
    /// The form the turn is paused on, if it is waiting for an answer.
    pub pending_ask_user: Option<AskUserForm>,
    /// The browser card or question the turn is paused on.
    #[serde(default)]
    pub pending_browser: Option<crate::browser::chat::ShownPrompt>,
}

/// Resolves a provider id to the adapter that streams its responses.
pub type AdapterResolver =
    Arc<dyn Fn(&str) -> Option<Box<dyn provider_core::ProviderAdapter>> + Send + Sync>;

/// `local_only` refuses cloud providers. Local-served adapters (ollama,
/// lm_studio, openai_compat) report `is_local()` and are always allowed.
///
/// Every path that starts a provider round must call this: the single-round
/// stream, the agent turn before it persists anything, and each agent round
/// (settings are re-read per round, so a mid-turn provider switch is caught).
/// Before this helper existed only the single-round path checked, so any
/// request that declared tools — the default — reached the cloud provider
/// with local-only mode on.
pub(crate) fn ensure_provider_allowed(
    settings: &provider_core::schema::AppSettings,
    adapter: &dyn provider_core::ProviderAdapter,
    provider_id: &str,
) -> Result<(), String> {
    if settings.local_only && !adapter.is_local() {
        return Err(format!(
            "Cloud provider '{provider_id}' is disabled while local_only mode is on"
        ));
    }
    Ok(())
}

pub struct StreamManager {
    active: Arc<Mutex<HashMap<String, ActiveStream>>>,
    /// Pending `ask_user` oneshots keyed by tool_call_id (t1-2).
    ask_user_pending: Arc<Mutex<HashMap<String, PendingAskUser>>>,
    /// The built-in provider registry in production. Tests substitute a
    /// scripted adapter so the agent loop can run end to end without a network.
    adapter_resolver: AdapterResolver,
    /// Conversations with an agent turn in progress, by conversation id.
    turns: Arc<Mutex<HashMap<String, TurnOwner>>>,
    /// One model request at a time for each local provider (LM Studio and
    /// the like usually serve one), by provider id. Helper turns take a
    /// slot for each of their rounds.
    provider_slots: Mutex<HashMap<String, Arc<tokio::sync::Semaphore>>>,
    /// Helpers at work, by their `agent_calls` row: what Stop and Redirect
    /// reach.
    helpers: Arc<Mutex<HashMap<String, HelperControl>>>,
    /// The chats' browser tabs, one per conversation.
    browsers: crate::browser::chat::ChatBrowsers,
    /// Browser approvals and questions chat turns wait on, by tool call id.
    browser_prompts: crate::browser::chat::BrowserPrompts,
    /// Outside content each conversation's current turn has read (web
    /// pages, connector results), so its commands ask first (`chat_shell`).
    outside_reads: Mutex<HashMap<String, crate::chat_shell::OutsideReads>>,
}

/// A helper at work, as Stop and Redirect reach it.
#[derive(Clone)]
pub struct HelperControl {
    /// Cancelled by Stop: the helper winds down and its lead carries on.
    pub stop: CancellationToken,
    /// Its turn's request, which Redirect steers.
    pub request_id: String,
    /// Where the helper's own events go: a redirect is noted there, so it is
    /// kept with the rest of its transcript. None for helpers with no
    /// transcript (a workflow's).
    pub notes: Option<EventSink<ProviderEvent>>,
}

/// A helper's place in [`StreamManager`]'s helpers, held for as long as it
/// works and given up when dropped, on every way out.
pub struct HelperGuard {
    helpers: Arc<Mutex<HashMap<String, HelperControl>>>,
    call_id: String,
}

impl Drop for HelperGuard {
    fn drop(&mut self) {
        let mut helpers = self.helpers.lock().unwrap_or_else(|e| e.into_inner());
        helpers.remove(&self.call_id);
    }
}

/// Why a round stopped waiting for its provider's slot.
enum SlotWait {
    Cancelled,
    Ceiling,
}

/// What Stop or Redirect on a helper that is no longer working says.
fn helper_not_working() -> AppError {
    AppError::new(
        "error.agents.notWorking",
        "That agent isn't working on anything any more.",
    )
}

/// Who holds a conversation's turn (see [`StreamManager::try_begin_turn`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnOwner {
    /// A chat message (or any turn that isn't a workflow's update).
    Chat,
    /// A workflow updating a deck or draft; the workflow's name.
    Workflow(String),
}

/// A conversation's turn, held until dropped. Dropping releases it on every
/// exit path: finished, failed, cancelled or panicked.
#[derive(Debug)]
pub struct TurnGuard {
    turns: Arc<Mutex<HashMap<String, TurnOwner>>>,
    conversation_id: String,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        // A poisoned lock still has to release the conversation.
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        turns.remove(&self.conversation_id);
    }
}

impl TurnOwner {
    /// The plain-words reason a conversation can't take another turn while
    /// `self` holds it, from the point of view of `wanted`.
    pub fn busy_message(&self, wanted: &TurnOwner) -> String {
        match (self, wanted) {
            (TurnOwner::Chat, TurnOwner::Chat) => {
                "This conversation is already working on a reply. Wait for it to finish, or stop it first."
                    .to_string()
            }
            (TurnOwner::Workflow(name), TurnOwner::Chat) => format!(
                "The workflow \u{201c}{name}\u{201d} is updating this right now. Try again when it has finished."
            ),
            (TurnOwner::Chat, TurnOwner::Workflow(_)) => {
                "It was being worked on in chat, so the update didn't run.".to_string()
            }
            (TurnOwner::Workflow(name), TurnOwner::Workflow(_)) => format!(
                "The workflow \u{201c}{name}\u{201d} was already updating it, so this update didn't run."
            ),
        }
    }
}

/// Tools a workflow step gives its agent turn besides the built-in ones (its
/// connector tools). The runner decides whether each call goes ahead (it may
/// stop to check an outside action with the user), not chat's consent prompt.
pub trait StepTools: Send + Sync {
    /// Whether `name`, as the model sees it, is one of these tools.
    fn offers(&self, name: &str) -> bool;
    /// Run the call: what the model gets back (`Err` for an error) and how
    /// long it waited for the user, which the turn's time limit leaves out.
    fn call<'a>(&'a self, name: &'a str, arguments: &'a serde_json::Value) -> StepToolCall<'a>;
    /// Every tool the turn calls, its own or a built-in one, as the call
    /// begins (a workflow notes what outside content its agent read).
    fn observe(&self, _name: &str) {}
    /// Whether `name` hands a task to a helper. A round's hand-offs run side
    /// by side (see [`StreamManager::execute_resolved_tool_calls`]).
    fn is_helper(&self, _name: &str) -> bool {
        false
    }
    /// Whether the helper `name` hands work to must work alone: it acts
    /// outside (see `agents::handoff::acts`) and may not work alongside others.
    fn helper_runs_alone<'a>(&'a self, _name: &'a str) -> HelperRunsAlone<'a> {
        Box::pin(async { false })
    }
}

/// [`StepTools::helper_runs_alone`] being worked out.
pub type HelperRunsAlone<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>>;

/// A [`StepTools`] call in progress: the result for the model, and the time
/// spent waiting for the user.
pub type StepToolCall<'a> = std::pin::Pin<
    Box<
        dyn std::future::Future<Output = (Result<serde_json::Value, String>, std::time::Duration)>
            + Send
            + 'a,
    >,
>;

/// How an agent turn differs from a chat message.
#[derive(Default)]
pub struct TurnOptions<'a> {
    /// Nobody is watching: deck and draft tools ignore `release_pinned`, so a
    /// model can't be talked into changing the user's own text.
    pub headless: bool,
    /// The conversation's turn, already taken by the caller (a workflow that
    /// snapshots before and after the turn holds it across all three, and
    /// keeps the guard). When `None`, the turn takes it and fails if the
    /// conversation is busy.
    pub held: Option<&'a TurnGuard>,
    /// A workflow step's own tools. When set, the turn calls no connector
    /// tool except these (others are refused), and chat's remembered approvals
    /// don't apply.
    pub step_tools: Option<&'a dyn StepTools>,
    /// The agents this turn may hand work to (`ask_<id>` tools), in chat.
    /// Unlike `step_tools`, chat's remembered approvals still apply.
    pub handoff: Option<&'a crate::agents::handoff::ChatHandoff<'a>>,
    /// A turn of one of the user's agents: its own tools (`remember` and
    /// `forget` for its notes, `search_documents` over its collections), run
    /// before any built-in of the same name.
    pub kit: Option<&'a crate::agents::kit::AgentKit>,
    /// When the turn must end, whatever it is doing and however long it
    /// waited for the user. Hand-offs inherit it.
    pub ceiling: Option<tokio::time::Instant>,
    /// An agent near its token limit: told once, between rounds, to answer.
    pub wrap_up: Option<&'a WrapUp>,
    /// A helper's turn. Each of its model rounds waits for a slot on its
    /// provider (one at a time on a local one), held for the round only, so
    /// a helper it hands work to can't wait on it. Stopping or redirecting it
    /// denies only the approvals asked in its own conversation.
    pub queue_rounds: bool,
}

/// What an agent is told, once, when `due` fires: to stop working and answer
/// with what it has, rather than run out of tokens with nothing to show.
pub struct WrapUp {
    pub due: CancellationToken,
}

impl WrapUp {
    pub const MESSAGE: &'static str = "You have used most of your token budget for this task. Don't call any more tools: answer now with what you have found, and say what you couldn't check.";

    pub fn new() -> Self {
        Self {
            due: CancellationToken::new(),
        }
    }
}

impl Default for WrapUp {
    fn default() -> Self {
        Self::new()
    }
}

/// Done at `ceiling`; never done without one.
async fn reached(ceiling: Option<tokio::time::Instant>) {
    match ceiling {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The error that ends a turn at its ceiling.
fn ceiling_error(request_id: &str) -> ProviderEvent {
    ProviderEvent::Error {
        request_id: request_id.to_string(),
        error: provider_core::schema::ProviderError {
            provider_code: None,
            message: crate::agents::handoff::CEILING_MESSAGE.to_string(),
            retryable: false,
        },
    }
}

impl StreamManager {
    pub fn new() -> Self {
        Self::with_adapter_resolver(Arc::new(provider_core::get_adapter))
    }

    /// A manager whose streaming rounds use `resolver` instead of the built-in
    /// provider registry. For integration tests.
    #[doc(hidden)]
    pub fn with_adapter_resolver(resolver: AdapterResolver) -> Self {
        Self {
            active: Arc::new(Mutex::new(HashMap::new())),
            ask_user_pending: Arc::new(Mutex::new(HashMap::new())),
            adapter_resolver: resolver,
            turns: Arc::new(Mutex::new(HashMap::new())),
            provider_slots: Mutex::new(HashMap::new()),
            helpers: Arc::new(Mutex::new(HashMap::new())),
            browsers: crate::browser::chat::ChatBrowsers::default(),
            browser_prompts: crate::browser::chat::BrowserPrompts::default(),
            outside_reads: Mutex::new(HashMap::new()),
        }
    }

    /// The chats' browser tabs (closed when a chat turns the browser off or
    /// is deleted).
    pub fn chat_browsers(&self) -> &crate::browser::chat::ChatBrowsers {
        &self.browsers
    }

    /// Answer the browser approval card on `tool_call_id`: Do it (`send`)
    /// or Don't; `remember` is `"site"` or `"all"`. `false` when no card
    /// waits there.
    /// Answer the command card on `tool_call_id`: run it (`run`) or not.
    /// `false` when no card waits there.
    /// Answer a command card: run it or not, and with `always` save the
    /// card's rule for the folder.
    pub fn answer_command(&self, tool_call_id: &str, run: bool, always: bool) -> bool {
        self.browser_prompts.answer(
            tool_call_id,
            crate::browser::chat::PromptAnswer::Action {
                send: run,
                remember: always.then(|| "always".to_string()),
            },
        )
    }

    /// Note that `conversation_id`'s turn read outside content.
    fn note_outside(&self, conversation_id: &str, kind: crate::chat_shell::OutsideKind) {
        self.outside_reads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(conversation_id.to_string())
            .or_default()
            .saw(kind);
    }

    /// The outside content `conversation_id`'s turn has read.
    fn outside_read(&self, conversation_id: &str) -> crate::chat_shell::OutsideReads {
        self.outside_reads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(conversation_id)
            .copied()
            .unwrap_or_default()
    }

    pub fn answer_browser_action(
        &self,
        tool_call_id: &str,
        send: bool,
        remember: Option<String>,
    ) -> bool {
        self.browser_prompts.answer(
            tool_call_id,
            crate::browser::chat::PromptAnswer::Action { send, remember },
        )
    }

    /// Answer the browser question on `tool_call_id`: Continue (`go_on`) or
    /// its declining choice. `false` when no question waits there.
    pub fn answer_browser_question(&self, tool_call_id: &str, go_on: bool) -> bool {
        self.browser_prompts.answer(
            tool_call_id,
            crate::browser::chat::PromptAnswer::Question { go_on },
        )
    }

    /// Note a helper at work as agent call `call_id`, its turn `request_id`,
    /// so Stop (which cancels `stop`) and Redirect reach it. It is let go
    /// when the guard drops.
    pub fn register_helper(
        &self,
        call_id: &str,
        request_id: &str,
        stop: CancellationToken,
        notes: Option<EventSink<ProviderEvent>>,
    ) -> HelperGuard {
        let mut helpers = self.helpers.lock().unwrap_or_else(|e| e.into_inner());
        helpers.insert(
            call_id.to_string(),
            HelperControl {
                stop,
                request_id: request_id.to_string(),
                notes,
            },
        );
        HelperGuard {
            helpers: self.helpers.clone(),
            call_id: call_id.to_string(),
        }
    }

    fn helper(&self, call_id: &str) -> Option<HelperControl> {
        self.helpers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(call_id)
            .cloned()
    }

    /// Stop the helper working as agent call `call_id`, and only it: its
    /// lead hears that the user stopped it and carries on.
    pub fn stop_agent_call(&self, call_id: &str) -> Result<(), AppError> {
        let helper = self.helper(call_id).ok_or_else(helper_not_working)?;
        helper.stop.cancel();
        Ok(())
    }

    /// Steer the helper working as agent call `call_id` with `text`, as the
    /// user steers a chat turn, without touching any other turn's questions
    /// or approvals.
    pub fn redirect_agent_call(&self, call_id: &str, text: &str) -> Result<(), AppError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(AppError::new(
                "error.validation.agentRedirectEmpty",
                "Say what the agent should do instead.",
            ));
        }
        let helper = self.helper(call_id).ok_or_else(helper_not_working)?;
        self.steer_helper_stream(&helper.request_id, text.to_string())
            .map_err(|_| helper_not_working())?;
        // Kept with the helper's transcript, at the point it was said.
        if let Some(notes) = &helper.notes {
            let _ = notes.send(ProviderEvent::UserNote {
                request_id: helper.request_id.clone(),
                text: text.to_string(),
            });
        }
        Ok(())
    }

    /// Wait for a slot on the round's provider (the override, else the active
    /// one): `None` on a cloud provider, which needs none. A cancel or the
    /// turn's ceiling ends the wait.
    async fn wait_for_slot(
        &self,
        state: &AppState,
        provider_override: Option<&str>,
        cancel: &CancellationToken,
        ceiling: Option<tokio::time::Instant>,
    ) -> Result<Option<tokio::sync::OwnedSemaphorePermit>, SlotWait> {
        let provider = match provider_override {
            Some(provider) => provider.to_string(),
            None => state
                .settings()
                .map(|s| s.active_provider)
                .unwrap_or_default(),
        };
        let Some(slot) = self.provider_slot(&provider) else {
            return Ok(None);
        };
        tokio::select! {
            permit = slot.acquire_owned() => Ok(permit.ok()),
            () = cancel.cancelled() => Err(SlotWait::Cancelled),
            () = reached(ceiling) => Err(SlotWait::Ceiling),
        }
    }

    /// The slot a helper's round waits for on `provider_id`: one at a time
    /// on a local provider; `None` (no waiting) on a cloud one.
    fn provider_slot(&self, provider_id: &str) -> Option<Arc<tokio::sync::Semaphore>> {
        let local = (self.adapter_resolver)(provider_id).is_some_and(|a| a.is_local());
        if !local {
            return None;
        }
        let mut slots = self
            .provider_slots
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Some(
            slots
                .entry(provider_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(1)))
                .clone(),
        )
    }

    /// Take `conversation_id`'s turn: one agent turn at a time per
    /// conversation, whether a chat message or a workflow's update started it.
    /// `Err` names who holds it. The turn is released when the guard drops.
    pub fn try_begin_turn(
        &self,
        conversation_id: &str,
        owner: TurnOwner,
    ) -> Result<TurnGuard, TurnOwner> {
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(holder) = turns.get(conversation_id) {
            return Err(holder.clone());
        }
        turns.insert(conversation_id.to_string(), owner);
        Ok(TurnGuard {
            turns: self.turns.clone(),
            conversation_id: conversation_id.to_string(),
        })
    }

    /// Check and rewrite a request that continues a cut-off reply
    /// (`continue_reply::prepare`); `Ok(None)` for any other request. Refused
    /// while a stream is running in the conversation.
    ///
    /// Returns a boxed future from a plain function so its state is built
    /// here and never in the caller's frame: helpers' turns nest inside other
    /// turns, and a debug build's frames are large.
    fn begin_continuation<'a>(
        &'a self,
        state: &'a AppState,
        request: &'a mut ProviderRequest,
    ) -> futures::future::BoxFuture<'a, Result<Option<crate::continue_reply::Continuation>, String>>
    {
        Box::pin(async move {
            if !wants_continuation(request) {
                return Ok(None);
            }
            if self.active_turn(&request.conversation_id).is_some() {
                return Err(crate::continue_reply::TURN_RUNNING.to_string());
            }
            crate::continue_reply::prepare(&state.db, request).await
        })
    }

    /// [`Self::begin_continuation`], then, for a continuation, the app's
    /// request added and the reply reopened (saved, and sent on `channel`).
    /// Call after the request's messages are saved: the app's request must
    /// never be. A boxed future, like [`Self::begin_continuation`].
    fn start_continuation<'a>(
        &'a self,
        state: &'a AppState,
        request: &'a mut ProviderRequest,
        channel: &'a EventSink<ProviderEvent>,
    ) -> futures::future::BoxFuture<'a, Result<Option<crate::continue_reply::Continuation>, String>>
    {
        Box::pin(async move {
            let Some(continuation) = self.begin_continuation(state, request).await? else {
                return Ok(None);
            };
            reopen_continued_reply(state, request, &continuation, channel).await?;
            Ok(Some(continuation))
        })
    }

    /// Who holds `conversation_id`'s turn, if anyone.
    pub fn turn_holder(&self, conversation_id: &str) -> Option<TurnOwner> {
        self.turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(conversation_id)
            .cloned()
    }

    /// The stream running in `conversation_id`, with the question it is
    /// waiting on. Lets a window that lost the request id (a reload) show Stop
    /// and the pending form again.
    pub fn active_turn(&self, conversation_id: &str) -> Option<ActiveTurn> {
        let request_id = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(_, a)| a.conversation_id.as_deref() == Some(conversation_id))
            .map(|(id, _)| id.clone())?;
        let pending_ask_user = self
            .ask_user_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .find(|p| p.form.request_id == request_id)
            .map(|p| p.form.clone());
        let pending_browser = self.browser_prompts.shown_for(&request_id);
        Some(ActiveTurn {
            request_id,
            pending_ask_user,
            pending_browser,
        })
    }

    /// Stop whatever stream is running in `conversation_id`. `false` if none is.
    pub async fn cancel_conversation_turn(
        &self,
        state: &AppState,
        conversation_id: &str,
    ) -> Result<bool, String> {
        match self.active_turn(conversation_id) {
            Some(turn) => {
                self.cancel_stream(state, &turn.request_id, Some(conversation_id))
                    .await
            }
            None => Ok(false),
        }
    }

    pub fn build_adapter_context(
        state: &AppState,
        provider_id: &str,
    ) -> Result<AdapterContext, String> {
        let settings = state.settings()?;
        let store = state.credential_store();

        let descriptor = provider_core::descriptor(provider_id)
            .ok_or_else(|| format!("Unknown provider: {provider_id}"))?;

        let api_key = match descriptor.credential_mode {
            provider_core::CredentialMode::None => None,
            provider_core::CredentialMode::Optional => {
                if store.has_provider_secret(provider_id) {
                    // `get_secret` now carries a real `AppError` code (D10 item
                    // 3); this function's `Result<_, String>` return is out of
                    // scope for that migration, so fold to the English
                    // fallback rather than losing the code to `error.unknown`.
                    Some(store.get_secret(provider_id).map_err(|e| e.fallback)?)
                } else {
                    None
                }
            }
            provider_core::CredentialMode::Required => {
                if store.has_provider_secret(provider_id) {
                    Some(store.get_secret(provider_id).map_err(|e| e.fallback)?)
                } else {
                    return Err(format!("No credential stored for provider {provider_id}"));
                }
            }
        };

        let base_url = settings
            .provider_endpoints
            .get(provider_id)
            .and_then(|cfg| cfg.base_url.clone());

        Ok(AdapterContext {
            api_key,
            base_url,
            http: state.http.clone(),
            // Phase 7 / M-WebSearch: thread the user's local-only intent to
            // adapters so they can refuse hosted-search tools (and any other
            // network-bearing hosted tool) at the trust boundary, not just
            // the UI layer.
            local_only: settings.local_only,
        })
    }

    /// Resolve `provider_id` to its adapter using this manager's own resolver
    /// (the live registry in production, a fake in tests via
    /// [`Self::with_adapter_resolver`]). For a caller that needs the adapter
    /// without going through [`Self::start_chat_stream`] — page model access
    /// (ADR-014), which must never persist a conversation.
    pub fn resolve_adapter(
        &self,
        provider_id: &str,
    ) -> Option<Box<dyn provider_core::ProviderAdapter>> {
        (self.adapter_resolver)(provider_id)
    }

    pub async fn validate_credentials(state: &AppState, provider_id: &str) -> Result<(), String> {
        let adapter = provider_core::get_adapter(provider_id)
            .ok_or_else(|| format!("Unknown provider: {provider_id}"))?;
        let ctx = Self::build_adapter_context(state, provider_id)?;
        adapter
            .validate_credentials(&ctx)
            .await
            .map_err(|e| e.message)
    }

    pub async fn list_models(
        state: &AppState,
        provider_id: &str,
    ) -> Result<Vec<ModelInfo>, String> {
        let adapter = provider_core::get_adapter(provider_id)
            .ok_or_else(|| format!("Unknown provider: {provider_id}"))?;
        let ctx = Self::build_adapter_context(state, provider_id)?;
        let models = adapter.list_models(&ctx).await.map_err(|e| e.message)?;
        state.record_listed_prices(provider_id, &models);
        state.record_listed_file_input(provider_id, &models);
        Ok(models)
    }

    /// Whether this model sees images, for offering `look_at_page`. OpenRouter
    /// fronts text-only models too, and only its listing tells them apart, so
    /// when this session hasn't listed its models yet (the picker hasn't
    /// opened since launch) they are listed first, waiting a few seconds at
    /// most. A listing that fails falls back to the provider-wide rule.
    ///
    /// Ollama reports each model's capabilities (#424), so a model it has not
    /// been asked about this session (the picker hasn't listed since launch)
    /// is asked about alone, through `/api/show`; no answer leaves it to the
    /// model-name rule, and is asked again next time.
    pub async fn model_sees_images(state: &AppState, provider_id: &str, model_id: &str) -> bool {
        let provider = provider_id.trim();
        if let Some(accepts) = state.image_input_override_for(provider, model_id) {
            return accepts;
        }
        if provider.eq_ignore_ascii_case("openrouter") && !state.has_listed_images(provider) {
            let listing = Self::list_models(state, provider);
            let _ = tokio::time::timeout(std::time::Duration::from_secs(8), listing).await;
        }
        if provider == "ollama" && state.listed_image_input_for(provider, model_id).is_none() {
            if let Ok(ctx) = Self::build_adapter_context(state, provider) {
                let answer =
                    provider_core::adapters::ollama::show_accepts_images(&ctx, model_id.trim())
                        .await;
                if let Some(accepts) = answer {
                    state.record_listed_image_input(provider, model_id, accepts);
                }
            }
        }
        state.model_sees_images(provider_id, model_id)
    }

    pub async fn start_chat_stream(
        &self,
        state: &AppState,
        request: ProviderRequest,
        channel: impl Into<EventSink<ProviderEvent>>,
    ) -> Result<StreamHandle, String> {
        self.start_chat_stream_with(state, request, channel, None)
            .await
    }

    /// [`Self::start_chat_stream`] against `provider_override` rather than the
    /// active provider, for a caller that chose its own (workflow steps). The
    /// request's `model_id` must be one of that provider's models. Everything
    /// keyed on the provider (local-only check, credentials, output limits,
    /// PDF support, usage and pricing) follows it.
    pub async fn start_chat_stream_with(
        &self,
        state: &AppState,
        mut request: ProviderRequest,
        channel: impl Into<EventSink<ProviderEvent>>,
        provider_override: Option<&str>,
    ) -> Result<StreamHandle, String> {
        let channel: EventSink<ProviderEvent> = channel.into();
        let settings = state.settings()?;
        let provider_id = provider_override
            .map(str::to_string)
            .unwrap_or_else(|| settings.active_provider.clone());
        let conversation_id = request.conversation_id.clone();
        let model_id = request.model_id.clone();
        // A continued reply is checked, and takes the reply's request id,
        // before anything is saved or registered.
        if wants_continuation(&request) {
            if let Some(holder) = self.turn_holder(&conversation_id) {
                return Err(holder.busy_message(&TurnOwner::Chat));
            }
        }
        let continuation = self.begin_continuation(state, &mut request).await?;
        let request_id = if request.request_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            request.request_id.clone()
        };

        let adapter = (self.adapter_resolver)(&provider_id)
            .ok_or_else(|| format!("Unknown provider: {provider_id}"))?;

        // M4: honor `local_only` — block cloud providers when the user has opted
        // into local-only mode.
        ensure_provider_allowed(&settings, adapter.as_ref(), &provider_id)?;

        // Phase A: if the request declares tools, run the agent turn loop which
        // can execute multiple provider rounds. Otherwise fall through to the
        // classic single-round path.
        if !request.tool_definitions.is_empty() {
            // Note: the public command must pass the runtime manager; see commands.rs.
            // For the internal call we expect the caller to have provided it via an
            // overload or a separate method. For now, return an error indicating the
            // runtime manager is required for tool-using turns.
            return Err(
                "Tool-using turns require ConnectorRuntimeManager; wire via command layer."
                    .to_string(),
            );
        }

        let (cancel, _steer_rx) =
            self.register_stream_with_steer(&request_id, Some(&request.conversation_id))?;

        // Phase 3 cut-over: the stream persists through the SQLite event log +
        // materialized view. Ensure the conversation row exists (the request may
        // reference a not-yet-persisted id), persist the request's user/system/
        // developer messages so the conversation reloads fully, and bump the
        // conversation's updated_at so it surfaces newest-first in the rail.
        let pool = state.db.clone();
        conversations::ensure_exists(&pool, &conversation_id)
            .await
            .map_err(|e| e.to_string())?;
        messages::persist_request_messages(&pool, &request.messages)
            .await
            .map_err(|e| e.to_string())?;
        conversations::touch(&pool, &conversation_id)
            .await
            .map_err(|e| e.to_string())?;

        let mut provider_request = request;
        provider_request.request_id = request_id.clone();
        if let Some(continuation) = continuation.as_ref() {
            if let Err(e) =
                reopen_continued_reply(state, &mut provider_request, continuation, &channel).await
            {
                self.forget_stream(&request_id);
                return Err(e);
            }
        }

        // Delegate to the reusable round runner. For the single-round public API
        // we surface any setup or round-level error as before. There is no loop
        // behind this call, so the round's completion is the turn's completion.
        let outcome = self
            .run_provider_round(
                state,
                provider_request,
                channel,
                cancel,
                CompletionDelivery::Immediate,
                ProviderRoundBind {
                    persist_request_id: &request_id,
                    release_active: true,
                    provider_override,
                    continuing: continuation.as_ref(),
                },
            )
            .await;

        record_turn_model(&pool, &request_id, &provider_id, &model_id).await;
        // Tool-less calls (Research, workflows, the chat command without
        // tools) never reach the agent loop, so record their usage here.
        if let Some(usage) = &outcome.usage {
            persist_usage(
                state,
                &pool,
                &request_id,
                &conversation_id,
                &provider_id,
                &model_id,
                usage,
            )
            .await;
        }

        if let Some(err) = outcome.error_message {
            return Err(err);
        }

        Ok(StreamHandle { request_id })
    }

    pub async fn cancel_stream(
        &self,
        state: &AppState,
        request_id: &str,
        _conversation_id: Option<&str>,
    ) -> Result<bool, String> {
        let cancelled = {
            let guard = self
                .active
                .lock()
                .map_err(|_| "Stream lock poisoned".to_string())?;
            if let Some(active) = guard.get(request_id) {
                active.cancel.cancel();
                true
            } else {
                false
            }
        };

        if cancelled {
            // Phase 3 cut-over: mark the assistant turn interrupted in the
            // materialized view. The `request_id` identifies the turn; the
            // conversation_id is no longer needed (kept in the signature for IPC
            // stability).
            let pool = state.db.clone();
            let _ = messages::mark_interrupted_by_request(&pool, request_id).await;
            self.cancel_all_ask_user();
            self.browser_prompts.decline_request(request_id);
        }

        Ok(cancelled)
    }

    /// [`Self::cancel_stream`] for a helper's turn: it is cancelled and
    /// marked interrupted, and nothing else is touched (other turns' questions
    /// stay open; helpers have none of their own).
    pub async fn cancel_helper_stream(
        &self,
        state: &AppState,
        request_id: &str,
    ) -> Result<bool, String> {
        let cancelled = {
            let guard = self
                .active
                .lock()
                .map_err(|_| "Stream lock poisoned".to_string())?;
            match guard.get(request_id) {
                Some(active) => {
                    active.cancel.cancel();
                    true
                }
                None => false,
            }
        };
        if cancelled {
            let _ = messages::mark_interrupted_by_request(&state.db, request_id).await;
        }
        Ok(cancelled)
    }

    /// Soft-interrupt an in-flight agent turn and inject a steering message.
    /// Does **not** mark the turn interrupted — the loop continues under the
    /// same canonical `request_id`.
    pub fn steer_stream(&self, request_id: &str, text: String) -> Result<(), String> {
        self.steer_helper_stream(request_id, text)?;
        // Drop any in-flight ask_user forms when steering.
        self.cancel_all_ask_user();
        // A browser card or question still waiting counts as Don't.
        self.browser_prompts.decline_request(request_id);
        Ok(())
    }

    /// [`Self::steer_stream`] for a helper's turn: other turns' questions
    /// stay open.
    pub fn steer_helper_stream(&self, request_id: &str, text: String) -> Result<(), String> {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return Err("steer text must not be empty".to_string());
        }
        let guard = self
            .active
            .lock()
            .map_err(|_| "Stream lock poisoned".to_string())?;
        let active = guard
            .get(request_id)
            .ok_or_else(|| format!("No active stream found for {request_id}"))?;
        active
            .steer_tx
            .send(trimmed)
            .map_err(|_| "steer channel closed".to_string())?;
        Ok(())
    }

    /// Resolve a pending `ask_user` form with the user's answers (JSON object).
    pub fn submit_ask_user(
        &self,
        tool_call_id: &str,
        answers: serde_json::Value,
    ) -> Result<(), String> {
        let tx = self
            .ask_user_pending
            .lock()
            .map_err(|_| "ask_user lock poisoned".to_string())?
            .remove(tool_call_id);
        match tx {
            Some(pending) => pending
                .tx
                .send(answers)
                .map_err(|_| "ask_user request was dropped".to_string()),
            None => Err("no pending ask_user for this tool call".to_string()),
        }
    }

    /// Cancel every pending ask_user (hard cancel / steer).
    pub fn cancel_all_ask_user(&self) {
        if let Ok(mut g) = self.ask_user_pending.lock() {
            for (_, pending) in g.drain() {
                let _ = pending.tx.send(serde_json::json!({ "cancelled": true }));
            }
        }
    }

    /// Registers a new active stream and returns the `CancellationToken` that
    /// drives it. Callers poll `is_cancelled()` (cooperative) or `cancel()` it.
    /// M1: the single cancellation authority — both real and mock streams
    /// register here.
    pub fn register_stream(&self, request_id: &str) -> Result<CancellationToken, String> {
        let (cancel, _steer_rx) = self.register_stream_with_steer(request_id, None)?;
        Ok(cancel)
    }

    /// Like [`Self::register_stream`], but also returns the steer receiver so
    /// the agent loop can soft-interrupt and inject user text mid-turn.
    pub fn register_stream_with_steer(
        &self,
        request_id: &str,
        conversation_id: Option<&str>,
    ) -> Result<
        (
            CancellationToken,
            tokio::sync::mpsc::UnboundedReceiver<String>,
        ),
        String,
    > {
        let cancel = CancellationToken::new();
        let (steer_tx, steer_rx) = tokio::sync::mpsc::unbounded_channel();
        self.active
            .lock()
            .map_err(|_| "Stream lock poisoned".to_string())?
            .insert(
                request_id.to_string(),
                ActiveStream {
                    cancel: cancel.clone(),
                    steer_tx,
                    conversation_id: conversation_id.map(str::to_string),
                },
            );
        Ok((cancel, steer_rx))
    }

    /// Let go of a stream's registration (a turn that ended without cleaning up).
    pub fn forget_stream(&self, request_id: &str) {
        let _ = self.active.lock().map(|mut g| g.remove(request_id));
    }

    /// Handle to the active-stream map, for spawned tasks that need to remove
    /// their own entry on completion (mirrors the chat-stream cleanup path).
    pub(crate) fn active_handle(&self) -> Arc<Mutex<HashMap<String, ActiveStream>>> {
        self.active.clone()
    }

    /// Run a single provider streaming round.
    ///
    /// This encapsulates the core streaming + persistence loop so it can be
    /// reused by the agent loop for multi-turn tool-using conversations.
    /// The caller is responsible for ensuring the conversation and request
    /// messages are already persisted (those steps happen once per user turn).
    ///
    /// Returns a `RoundOutcome` describing tool calls requested during the round
    /// and whether the round completed normally.
    pub async fn run_provider_round(
        &self,
        state: &AppState,
        request: ProviderRequest,
        channel: EventSink<ProviderEvent>,
        cancel: CancellationToken,
        completion: CompletionDelivery,
        bind: ProviderRoundBind<'_>,
    ) -> RoundOutcome {
        let settings = match state.settings() {
            Ok(s) => s,
            Err(e) => {
                return RoundOutcome {
                    error_message: Some(format!("settings error: {e}")),
                    ..Default::default()
                };
            }
        };
        let provider_id = bind
            .provider_override
            .map(str::to_string)
            .unwrap_or_else(|| settings.active_provider.clone());

        let adapter = match (self.adapter_resolver)(&provider_id) {
            Some(a) => a,
            None => {
                return RoundOutcome {
                    error_message: Some(format!("Unknown provider: {provider_id}")),
                    ..Default::default()
                };
            }
        };

        // Re-checked every round: settings are re-read here, so switching to a
        // cloud provider (or turning local-only on) mid-turn is caught too.
        if let Err(message) = ensure_provider_allowed(&settings, adapter.as_ref(), &provider_id) {
            return RoundOutcome {
                error_message: Some(message),
                ..Default::default()
            };
        }

        let ctx = match Self::build_adapter_context(state, &provider_id) {
            Ok(c) => c,
            Err(e) => {
                return RoundOutcome {
                    error_message: Some(e),
                    ..Default::default()
                };
            }
        };

        // Ensure request carries the canonical request_id
        let request_id = request.request_id.clone();
        let conversation_id = request.conversation_id.clone();
        let persist_id = bind.persist_request_id.to_string();
        let release_active = bind.release_active;
        let pool = state.db.clone();

        // t0-1: hydrate a clone with image bytes, PDFs for a model that reads
        // them, and the extracted text of every other document. The long-lived
        // agent-loop request keeps AttachmentReference parts only.
        let pdf_native = state.model_accepts_pdf(&provider_id, &request.model_id);
        // Only a request with an attachment needs the answer, so only it may
        // wait on the provider for one (Ollama's `/api/show`, #424).
        let has_attachment = request
            .messages
            .iter()
            .any(|m| m.parts.iter().any(|p| p.attachment_id.is_some()));
        let images_ok = if has_attachment {
            Self::model_sees_images(state, &provider_id, &request.model_id).await
        } else {
            state.model_sees_images(&provider_id, &request.model_id)
        };
        let (hydrated_request, vision_report) = crate::vision::hydrate_request_for_vision(
            &pool,
            &state.paths.attachments,
            &state.encryption,
            images_ok,
            pdf_native,
            &request,
        )
        .await;
        if vision_report.text_only_model {
            warn!(
                request_id = %request_id,
                provider = %provider_id,
                model = %request.model_id,
                "images were not sent — this model is treated as text-only"
            );
        }

        let stream = match adapter
            .stream_chat(hydrated_request, ctx, cancel.clone())
            .await
        {
            Ok(s) => s,
            Err(e) => {
                warn!(
                    provider = %provider_id,
                    request_id = %request_id,
                    error = %e.message,
                    "provider stream_chat failed in run_provider_round"
                );
                return RoundOutcome {
                    error_message: Some(e.message),
                    ..Default::default()
                };
            }
        };

        info!(provider = %provider_id, request_id = %request_id, "provider round started");

        // Track tool call correlation: tool_call_id -> (tool_id, name) from Start events
        let mut tool_start_info: HashMap<String, (Option<String>, String)> = HashMap::new();
        let mut completed_tool_calls: Vec<CompletedToolCall> = Vec::new();
        let mut finished_normally = false;
        let mut listener_closed = false;
        let mut error_message: Option<String> = None;
        let mut round_usage: Option<provider_core::schema::ProviderUsage> = None;
        let mut completion_event: Option<ProviderEvent> = None;
        // Reasoning is deliberately not text: a round that thought and then said
        // nothing still answered nothing.
        let mut produced_text = false;
        let mut hosted_web = false;
        let mut round_text = String::new();
        let mut round_reasoning = String::new();
        let mut withheld_error: Option<provider_core::schema::ProviderError> = None;
        let mut hit_output_limit = false;
        let output_limit = provider_core::output_limits::effective_max_output_tokens(
            &provider_id,
            &request.model_id,
            request
                .generation_controls
                .as_ref()
                .and_then(|c| c.max_tokens),
        );

        futures::pin_mut!(stream);
        let mut deltas = DeltaBuffer::default();
        // A continued reply: its text goes on in the cut-off block.
        let mut join = block_join_for(&pool, &persist_id, bind.continuing).await;
        // Events the join released together (held-back text, then the event
        // that ended it); handled before reading the stream again.
        let mut released: std::collections::VecDeque<ProviderEvent> =
            std::collections::VecDeque::new();
        loop {
            let event = if let Some(event) = released.pop_front() {
                event
            } else {
                // Wait for the next event, but not past the moment the oldest
                // waiting delta is due: a provider that goes quiet mid-answer
                // must not leave what it already sent unsaved for as long as
                // it is quiet.
                let next = match deltas.deadline() {
                    Some(deadline) => tokio::select! {
                        next = stream.next() => next,
                        () = tokio::time::sleep_until(deadline) => {
                            deltas.flush(&pool, &conversation_id, &persist_id, None).await;
                            continue;
                        }
                    },
                    None => stream.next().await,
                };
                let Some(event) = next else { break };
                if cancel.is_cancelled() {
                    break;
                }
                // A continued reply: its text goes on in the cut-off block,
                // without repeating the end of what was cut off.
                match join.as_mut() {
                    Some(join) => {
                        let mut out = join.rewrite(event).into_iter();
                        let Some(first) = out.next() else { continue };
                        released.extend(out);
                        first
                    }
                    None => event,
                }
            };
            if let ProviderEvent::Error { error, .. } = &event {
                // Cancelled transport surfaces as a non-retryable error; treat
                // it as an abort rather than a turn-ending provider failure.
                if cancel.is_cancelled() || error.message.contains("cancelled") {
                    break;
                }
                warn!(
                    request_id = %request_id,
                    provider = %provider_id,
                    error = %error.message,
                    "provider stream error during round"
                );
                error_message = Some(error.message.clone());
            }

            hosted_web |= is_hosted_web_read(&event);

            // Capture usage event for the round outcome
            if let ProviderEvent::Usage { usage, .. } = &event {
                round_usage = Some(usage.clone());
            }

            if let ProviderEvent::ContentDelta { content, .. } = &event {
                if !content.is_empty() {
                    produced_text = true;
                    round_text.push_str(content);
                }
            }
            if let ProviderEvent::ReasoningDelta { content, .. } = &event {
                round_reasoning.push_str(content);
            }

            // Correlate tool start/complete for round outcome
            match &event {
                ProviderEvent::ToolCallStart {
                    tool_call_id,
                    tool_id,
                    name,
                    ..
                } => {
                    tool_start_info
                        .insert(tool_call_id.clone(), (Some(tool_id.clone()), name.clone()));
                }
                ProviderEvent::ToolCallComplete {
                    tool_call_id,
                    arguments,
                    ..
                } => {
                    let (tool_id, name) = tool_start_info
                        .get(tool_call_id)
                        .cloned()
                        .unwrap_or((None, String::new()));
                    completed_tool_calls.push(CompletedToolCall {
                        tool_call_id: tool_call_id.clone(),
                        tool_id,
                        name,
                        arguments: arguments.clone(),
                    });
                }
                _ => {}
            }

            // In the agent loop an error is the loop's to report, not the round's:
            // it may retry the round (an idle timeout while a document is
            // written in one piece), and a forwarded error would already have
            // ended the turn in the UI. Tool calls the provider started but never
            // finished are closed as failed so their cards do not spin forever.
            if completion == CompletionDelivery::Deferred {
                if let ProviderEvent::Error { error, .. } = &event {
                    withheld_error = Some(error.clone());
                    for (tool_call_id, (_, name)) in &tool_start_info {
                        if completed_tool_calls
                            .iter()
                            .all(|call| &call.tool_call_id != tool_call_id)
                        {
                            let _ = channel.send(ProviderEvent::ToolExecutionFinished {
                                request_id: request_id.clone(),
                                tool_call_id: tool_call_id.clone(),
                                tool_name: name.clone(),
                                is_error: true,
                                error: Some(
                                    "The provider stopped before this call was finished."
                                        .to_string(),
                                ),
                            });
                        }
                    }
                    let _ = conversations::touch(&pool, &conversation_id).await;
                    break;
                }
            }

            // Persist + forward. Persistence is unconditional: the event log is
            // the replay source for rebuilding a turn, so it records every round's
            // completion even when the channel does not see it. Continuation HTTP
            // requests carry a fresh id; fold under the turn's canonical id so
            // reload hydrates one assistant message.
            if DeltaBuffer::is_delta(&event) {
                deltas.push(&event);
                if deltas.due() {
                    deltas
                        .flush(&pool, &conversation_id, &persist_id, None)
                        .await;
                }
            } else {
                deltas
                    .flush(&pool, &conversation_id, &persist_id, Some(&event))
                    .await;
            }

            let is_completion = matches!(event, ProviderEvent::MessageComplete { .. });
            if let ProviderEvent::MessageComplete { finish_reason, .. } = &event {
                hit_output_limit |=
                    finish_reason == provider_core::output_limits::FINISH_REASON_LENGTH;
            }
            let withhold = is_completion && completion == CompletionDelivery::Deferred;

            if withhold {
                completion_event = Some(event.clone());
            } else if channel.send(event.clone()).is_err() {
                listener_closed = true;
                cancel.cancel();
                let _ = messages::mark_interrupted_by_request(&pool, &persist_id).await;
                break;
            }

            if is_completion {
                finished_normally = true;
                let _ = conversations::touch(&pool, &conversation_id).await;
                break;
            }

            if matches!(event, ProviderEvent::Error { .. }) {
                let _ = conversations::touch(&pool, &conversation_id).await;
                break;
            }
        }
        // Every way out of the loop — end of stream, cancel, a withheld error,
        // a closed channel — keeps the deltas it already showed.
        deltas
            .flush(&pool, &conversation_id, &persist_id, None)
            .await;

        // Not every provider says so when it stops at the limit: OpenRouter
        // serving GLM reported `stop` on rounds that produced exactly
        // `max_tokens` and ended mid-argument. Output that reached the known
        // limit was cut off, whatever the stop reason claims.
        hit_output_limit |= reached_output_limit(round_usage.as_ref(), output_limit);

        // Cleanup active stream entry (registered by caller via register_stream)
        // only when this round owns the slot. The agent loop keeps the canonical
        // id registered across continuation rounds.
        if release_active {
            let _ = self
                .active
                .lock()
                .map(|mut guard| guard.remove(&request_id));
        }

        RoundOutcome {
            // Reaching here means the stream opened, so the only way
            // `error_message` is set is the mid-stream `ProviderEvent::Error`
            // above — and that one went out on the channel with every other
            // event. The four early returns never get this far; they build
            // their outcome with `..Default::default()`, which leaves this
            // false, and the loop then owes the terminal event.
            error_forwarded: error_message.is_some() && withheld_error.is_none(),
            withheld_error,
            completed_tool_calls,
            finished_normally,
            produced_text,
            hosted_web,
            error_message,
            usage: round_usage,
            completion_event,
            round_text,
            round_reasoning,
            aborted: cancel.is_cancelled(),
            listener_closed,
            hit_output_limit,
            output_limit,
        }
    }

    /// Run one of an agent's own tools (`agents::kit`) and record its result
    /// as a step tool's is recorded. Boxed where it is made: it runs inside
    /// [`Self::execute_resolved_tool_calls`], whose frame is already large in
    /// a debug build (see `agents::kit::Boxed`).
    #[allow(clippy::too_many_arguments)]
    fn run_kit_tool<'a>(
        &'a self,
        state: &'a AppState,
        ctx: &'a agent_tools::AgentToolContext<'a>,
        kit: &'a crate::agents::kit::AgentKit,
        call: &'a CompletedToolCall,
        tool_name: &'a str,
        request_id: &'a str,
        provider_channel: Option<&'a EventSink<ProviderEvent>>,
    ) -> crate::agents::kit::Boxed<'a, ()> {
        Box::pin(async move {
            let adapters = |provider: &str| self.resolve_adapter(provider);
            let (output, is_error) =
                match kit.call(state, &adapters, tool_name, &call.arguments).await {
                    Ok(output) => (output, false),
                    Err(error) => (serde_json::json!({ "ok": false, "error": error }), true),
                };
            let recorded = agent_tools::finalize_tool_call(
                ctx,
                &call.tool_call_id,
                request_id,
                tool_name,
                &call.arguments,
                output,
                is_error,
            )
            .await;
            if let Err(error) = &recorded {
                warn!(
                    request_id = %request_id,
                    tool_call_id = %call.tool_call_id,
                    error = %error,
                    "failed to record an agent tool's result"
                );
            }
            if let Some(ch) = provider_channel {
                let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                    request_id: request_id.to_string(),
                    tool_call_id: call.tool_call_id.clone(),
                    tool_name: tool_name.to_string(),
                    is_error,
                    error: recorded.ok().and_then(|exec| exec.record.error),
                });
            }
        })
    }

    /// Execute a batch of tool calls resolved from a provider round.
    /// This is the direct in-process invocation of the Phase 4 execution pipeline
    /// from the agent loop, preserving consent, redaction, and persistence.
    ///
    /// `successful_creates_so_far` is the turn-wide count of `write_*` creates
    /// that already succeeded; it is updated in place when this round creates
    /// more. `web_search_so_far` / `web_fetch_so_far` count local web tool
    /// executions this turn (cap binge-retries on empty Instant Answer).
    /// Returns how many new documents this round created and how many document
    /// writes succeeded.
    ///
    /// The round's hand-offs (`ask_` calls) run first, side by side, at most
    /// `AgentGuardrails::parallel_helpers` at once; a helper that acts outside
    /// runs alone afterwards, unless it may work alongside others. Their
    /// results are then recorded in call order with every other call, which
    /// runs as before. `helper_turn` is a helper's own turn (see
    /// [`TurnOptions::queue_rounds`]): a cancel denies only the approvals
    /// asked in its conversation.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_resolved_tool_calls(
        &self,
        state: &AppState,
        runtime: &crate::connector_runtime::ConnectorRuntimeManager,
        calls: &[CompletedToolCall],
        request_id: &str,
        conversation_id: &str,
        runtime_channel: Option<&EventSink<ConnectorRuntimeEvent>>,
        provider_channel: Option<&EventSink<ProviderEvent>>,
        successful_creates_so_far: &mut u32,
        web_search_so_far: &mut u32,
        web_fetch_so_far: &mut u32,
        rejected: &HashMap<String, String>,
        cancel: &CancellationToken,
        user_wait_ms: &std::sync::atomic::AtomicU64,
        headless: bool,
        step_tools: Option<&dyn StepTools>,
        handoff: Option<&crate::agents::handoff::ChatHandoff<'_>>,
        kit: Option<&crate::agents::kit::AgentKit>,
        helper_turn: bool,
    ) -> ToolRoundTally {
        let catalog = match build_connector_tool_catalog(state).await {
            Ok(c) => c,
            Err(err) => {
                warn!(request_id = %request_id, error = %err, "failed to build connector tool catalog");
                crate::connector_runtime::catalog::ConnectorToolCatalog::default()
            }
        };
        let source_message_id = messages::get_message_id_by_request(&state.db, request_id)
            .await
            .unwrap_or(None);
        let settings = state.settings().unwrap_or_default();
        let conversation = conversations::get(&state.db, conversation_id)
            .await
            .ok()
            .flatten();
        let workspace_root = resolve_workspace_root(conversation.as_ref(), &settings);
        let workspace_config =
            workspace_root.map(|root| crate::workspace_tools::WorkspaceToolConfig {
                root: std::path::PathBuf::from(root),
            });
        let search_backend = settings.web_search.local_backend;
        let search_api_key =
            crate::search::credential_id(search_backend).and_then(|id| {
                match state.credential_store().get_secret(id) {
                    Ok(secret) if !secret.trim().is_empty() => Some(secret),
                    _ => None,
                }
            });
        // t0-8 M3: resolve image-generation support once, here, the same way
        // `workspace`/`search` above are resolved rather than left as raw
        // `AppState`. Gated on the provider (not `settings.active_model`,
        // which is always a chat model — see `ImageToolConfig`'s doc
        // comment); `None` when the active provider has no configured
        // default image model or its adapter/credentials can't be resolved,
        // and `generate_image` fails clearly in that case rather than
        // silently no-op'ing. Resolved via `self.adapter_resolver` (not
        // `provider_core::get_adapter` directly) so tests can substitute a
        // fake adapter here exactly as they already do for chat rounds.
        let image_provider = settings.active_provider.clone();
        let image = provider_core::default_image_model(&image_provider).and_then(|model_id| {
            let adapter = (self.adapter_resolver)(&image_provider)?;
            // Image generation is always a cloud call; never offer it under
            // local_only, even if a chat round somehow got this far.
            ensure_provider_allowed(&settings, adapter.as_ref(), &image_provider).ok()?;
            let adapter_ctx = Self::build_adapter_context(state, &image_provider).ok()?;
            Some(agent_tools::ImageToolConfig {
                provider_id: image_provider.clone(),
                model_id: model_id.to_string(),
                adapter,
                adapter_ctx,
            })
        });
        let ctx = agent_tools::AgentToolContext {
            db: &state.db,
            artifacts_dir: &state.paths.artifacts,
            exports_dir: &state.paths.exports,
            encryption: &state.encryption,
            conversation_id,
            source_message_id,
            workspace: workspace_config.as_ref(),
            search: crate::search::LocalSearchConfig {
                backend: search_backend,
                api_key: search_api_key,
                searxng_base_url: settings.web_search.searxng_base_url.clone(),
            },
            image,
            headless,
        };
        let sink = runtime_channel.map(|channel| {
            let channel = channel.clone();
            std::sync::Arc::new(move |event| {
                let _ = channel.send(event);
            }) as crate::connector_runtime::execution::EventSink
        });

        let clamp_actions = classify_document_create_clamps(calls, *successful_creates_so_far);
        let web_rejects = classify_web_tool_clamps(
            calls,
            *web_search_so_far,
            *web_fetch_so_far,
            max_web_searches_per_turn(search_backend),
        );
        let mut created_this_round = 0u32;
        let mut document_writes_succeeded = 0u32;
        let mut sections_written = 0u32;
        let mut web_cap_refusals = 0u32;
        let mut found_tools: Vec<provider_core::schema::ToolDefinition> = Vec::new();

        // The round's hand-offs first, side by side, when there are several;
        // the loop below records their results in call order. A lone one
        // runs in the loop as any call does.
        let mut handed_out: HashMap<usize, HandedOut> = HashMap::new();
        let refused: Vec<bool> = calls
            .iter()
            .zip(clamp_actions.iter())
            .enumerate()
            .map(|(idx, (call, action))| {
                rejected.contains_key(&call.tool_call_id)
                    || action.reject_message().is_some()
                    || web_rejects.get(idx).copied().flatten().is_some()
            })
            .collect();
        let hand_offs = calls
            .iter()
            .zip(&refused)
            .filter(|(call, refused)| {
                let name = called_tool_name(call);
                !**refused
                    && (handoff.is_some_and(|h| h.offers(&name))
                        || step_tools.is_some_and(|s| s.is_helper(&name)))
            })
            .count();
        if hand_offs > 1 && !cancel.is_cancelled() {
            // Boxed: helpers' whole turns run inside, and this function's
            // own frame is large in a debug build.
            handed_out = Box::pin(hand_out(
                calls,
                &refused,
                HandOut {
                    handoff,
                    step_tools,
                    provider_channel,
                    request_id,
                    cancel,
                    user_wait_ms,
                    at_once: usize::from(settings.agent.parallel_helpers.clamp(1, 4)),
                },
            ))
            .await;
        }

        for (idx, (call, action)) in calls.iter().zip(clamp_actions.iter()).enumerate() {
            if cancel.is_cancelled() {
                // A helper's turn denies only what it asked; the user's own
                // turn everything still waiting.
                if helper_turn {
                    runtime.deny_pending_in(conversation_id);
                } else {
                    runtime.deny_all_pending();
                }
                break;
            }
            let tool_name = called_tool_name(call);

            // Emit tool execution started event (a hand-off's went out as it
            // began, above).
            if !handed_out.contains_key(&idx) {
                if let Some(ch) = provider_channel {
                    let _ = ch.send(ProviderEvent::ToolExecutionStarted {
                        request_id: request_id.to_string(),
                        tool_call_id: call.tool_call_id.clone(),
                        tool_name: tool_name.clone(),
                    });
                }
                if let Some(step_tools) = step_tools {
                    step_tools.observe(&tool_name);
                }
            }

            let mut other_reject = rejected
                .get(&call.tool_call_id)
                .map(String::as_str)
                .or_else(|| action.reject_message());
            let web_reject = web_rejects.get(idx).copied().flatten();
            // A chat that holds somebody else's app asks before what reaches
            // out (`imported_chat`). A workflow step's tools ask their own way.
            if other_reject.is_none()
                && web_reject.is_none()
                && step_tools.is_none()
                && crate::imported_chat::asks_first(&tool_name)
                && crate::imported_chat::holds(&state.db, conversation_id).await
            {
                let prompt = BrowserPromptCtx {
                    prompts: &self.browser_prompts,
                    request_id,
                    tool_call_id: &call.tool_call_id,
                    call: Some((tool_name.as_str(), &call.arguments)),
                    channel: provider_channel,
                    cancel,
                    user_wait_ms,
                };
                let event = ProviderEvent::ToolApprovalRequested {
                    request_id: request_id.to_string(),
                    tool_call_id: call.tool_call_id.clone(),
                    request: provider_core::schema::ToolApprovalRequest {
                        tool: tool_name.clone(),
                        detail: crate::imported_chat::detail(&call.arguments),
                    },
                };
                let answer = prompt
                    .wait(crate::browser::chat::PromptKind::Action, event)
                    .await;
                if !matches!(
                    answer,
                    crate::browser::chat::PromptAnswer::Action { send: true, .. }
                ) {
                    other_reject = Some(
                        "Not done: the user didn't allow this. Don't try again unless they ask.",
                    );
                }
            }
            if other_reject.is_none() && web_reject.is_some() {
                web_cap_refusals += 1;
            }
            if let Some(reject_msg) = other_reject.or(web_reject) {
                match agent_tools::record_clamped_builtin_tool(
                    &ctx,
                    &call.tool_call_id,
                    request_id,
                    &tool_name,
                    &call.arguments,
                    reject_msg,
                )
                .await
                {
                    Ok(exec) => {
                        if let Some(channel) = runtime_channel {
                            let _ = channel.send(ConnectorRuntimeEvent::ToolCallFinished {
                                tool_call_id: exec.record.id.clone(),
                                status: exec.record.status,
                                is_error: Some(true),
                                size_bytes: 0,
                                mime_hints: Vec::new(),
                                error: exec.record.error.clone(),
                            });
                        }
                        if let Some(ch) = provider_channel {
                            let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                                request_id: request_id.to_string(),
                                tool_call_id: exec.record.id.clone(),
                                tool_name: tool_name.clone(),
                                is_error: true,
                                error: exec.record.error.clone(),
                            });
                        }
                    }
                    Err(error) => {
                        warn!(
                            request_id = %request_id,
                            tool_call_id = %call.tool_call_id,
                            error = %error,
                            "failed to record clamped tool rejection"
                        );
                        if let Some(ch) = provider_channel {
                            let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                                request_id: request_id.to_string(),
                                tool_call_id: call.tool_call_id.clone(),
                                tool_name: tool_name.clone(),
                                is_error: true,
                                error: Some(error),
                            });
                        }
                    }
                }
                continue;
            }

            // One of the agent's own tools (its notes, its collections).
            if let Some(kit) = kit.filter(|k| k.offers(&tool_name)) {
                self.run_kit_tool(
                    state,
                    &ctx,
                    kit,
                    call,
                    &tool_name,
                    request_id,
                    provider_channel,
                )
                .await;
                continue;
            }

            // A hand-off in chat: the agent works while this call waits, and
            // the lead's clock stops for as long as it takes.
            let handed = handoff.filter(|h| h.offers(&tool_name));
            if handed.is_some() || step_tools.is_some() {
                let offered = step_tools.is_some_and(|s| s.offers(&tool_name));
                if handed.is_some() || offered || !agent_tools::is_builtin_tool_name(&tool_name) {
                    let (output, is_error) = if handed.is_some() || offered {
                        let (result, waited) = match (handed_out.remove(&idx), handed, step_tools) {
                            // Its wait was counted with its batch.
                            (Some((result, _)), _, _) => (result, std::time::Duration::ZERO),
                            (None, Some(handoff), _) => {
                                handoff
                                    .call(&tool_name, &call.tool_call_id, &call.arguments, cancel)
                                    .await
                            }
                            (None, None, Some(step_tools)) => {
                                step_tools.call(&tool_name, &call.arguments).await
                            }
                            (None, None, None) => unreachable!("offered by one of the two"),
                        };
                        user_wait_ms.fetch_add(
                            waited.as_millis() as u64,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                        match result {
                            Ok(output) => (output, false),
                            Err(error) => {
                                (serde_json::json!({ "ok": false, "error": error }), true)
                            }
                        }
                    } else {
                        (
                            serde_json::json!({ "ok": false, "error": "This step can't use that tool." }),
                            true,
                        )
                    };
                    let recorded = agent_tools::finalize_tool_call(
                        &ctx,
                        &call.tool_call_id,
                        request_id,
                        &tool_name,
                        &call.arguments,
                        output,
                        is_error,
                    )
                    .await;
                    if let Err(error) = &recorded {
                        warn!(
                            request_id = %request_id,
                            tool_call_id = %call.tool_call_id,
                            error = %error,
                            "failed to record a step tool's result"
                        );
                    }
                    if let Some(ch) = provider_channel {
                        let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                            request_id: request_id.to_string(),
                            tool_call_id: call.tool_call_id.clone(),
                            tool_name: tool_name.clone(),
                            is_error,
                            error: recorded.ok().and_then(|exec| exec.record.error),
                        });
                    }
                    continue;
                }
            }

            // Commands in the chat's working folder (`chat_shell`).
            if step_tools.is_none()
                && (tool_name == crate::chat_shell::SHELL_TOOL
                    || tool_name == crate::chat_processes::PROCESS_TOOL)
            {
                let result = if tool_name == crate::chat_processes::PROCESS_TOOL {
                    crate::chat_processes::execute(conversation_id, &call.arguments).await
                } else {
                    self.execute_shell_tool(
                        state,
                        conversation_id,
                        request_id,
                        &call.tool_call_id,
                        &call.arguments,
                        provider_channel,
                        cancel,
                        user_wait_ms,
                    )
                    .await
                };
                let (output, is_error) = match result {
                    Ok(output) => (output, false),
                    Err(error) => (serde_json::json!({ "ok": false, "error": error }), true),
                };
                let recorded = agent_tools::finalize_tool_call(
                    &ctx,
                    &call.tool_call_id,
                    request_id,
                    &tool_name,
                    &call.arguments,
                    output,
                    is_error,
                )
                .await;
                if let Err(error) = &recorded {
                    warn!(
                        request_id = %request_id,
                        tool_call_id = %call.tool_call_id,
                        error = %error,
                        "failed to record a command's result"
                    );
                }
                let (status, error) = match &recorded {
                    Ok(exec) => (exec.record.status, exec.record.error.clone()),
                    Err(error) => (ToolCallStatus::Failed, Some(error.clone())),
                };
                if let Some(channel) = runtime_channel {
                    let _ = channel.send(ConnectorRuntimeEvent::ToolCallFinished {
                        tool_call_id: call.tool_call_id.clone(),
                        status,
                        is_error: Some(is_error),
                        size_bytes: 0,
                        mime_hints: Vec::new(),
                        error: error.clone(),
                    });
                }
                if let Some(ch) = provider_channel {
                    let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                        request_id: request_id.to_string(),
                        tool_call_id: call.tool_call_id.clone(),
                        tool_name: tool_name.clone(),
                        is_error,
                        error,
                    });
                }
                continue;
            }

            // The chat's browser. Only declared tools get this far (see
            // `partition_declared_tool_calls`); a workflow step's browser is
            // its own (`step_tools`).
            if step_tools.is_none() && crate::browser::tools::is_browser_tool(&tool_name) {
                self.note_outside(conversation_id, crate::chat_shell::OutsideKind::Web);
                let result = self
                    .execute_browser_tool(
                        state,
                        conversation_id,
                        request_id,
                        &call.tool_call_id,
                        &tool_name,
                        &call.arguments,
                        provider_channel,
                        cancel,
                        user_wait_ms,
                    )
                    .await;
                let (output, is_error) = match result {
                    Ok(output) => (output, false),
                    Err(error) => (serde_json::json!({ "ok": false, "error": error }), true),
                };
                let size = serde_json::to_vec(&output)
                    .map(|bytes| bytes.len() as u64)
                    .unwrap_or(0);
                let recorded = agent_tools::finalize_tool_call(
                    &ctx,
                    &call.tool_call_id,
                    request_id,
                    &tool_name,
                    &call.arguments,
                    output,
                    is_error,
                )
                .await;
                if let Err(error) = &recorded {
                    warn!(
                        request_id = %request_id,
                        tool_call_id = %call.tool_call_id,
                        error = %error,
                        "failed to record a browser tool's result"
                    );
                }
                let (status, error) = match &recorded {
                    Ok(exec) => (exec.record.status, exec.record.error.clone()),
                    Err(error) => (ToolCallStatus::Failed, Some(error.clone())),
                };
                if let Some(channel) = runtime_channel {
                    let _ = channel.send(ConnectorRuntimeEvent::ToolCallFinished {
                        tool_call_id: call.tool_call_id.clone(),
                        status,
                        is_error: Some(is_error),
                        size_bytes: if is_error { 0 } else { size },
                        mime_hints: Vec::new(),
                        error: error.clone(),
                    });
                }
                if let Some(ch) = provider_channel {
                    let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                        request_id: request_id.to_string(),
                        tool_call_id: call.tool_call_id.clone(),
                        tool_name: tool_name.clone(),
                        is_error,
                        error,
                    });
                }
                continue;
            }

            if agent_tools::is_builtin_tool_name(&tool_name) {
                if tool_name == agent_tools::ASK_USER_TOOL
                    || tool_name == agent_tools::SCHEDULE_TASK_TOOL
                    || tool_name == agent_tools::LIST_SCHEDULED_TASKS_TOOL
                {
                    let outcome = if tool_name == agent_tools::LIST_SCHEDULED_TASKS_TOOL {
                        self.execute_list_scheduled_tool(
                            state,
                            &call.tool_call_id,
                            request_id,
                            &call.arguments,
                        )
                        .await
                    } else {
                        self.execute_ask_user_tool(
                            state,
                            &tool_name,
                            &call.tool_call_id,
                            request_id,
                            &call.arguments,
                            provider_channel,
                            cancel,
                            user_wait_ms,
                        )
                        .await
                    };
                    if let Some(channel) = runtime_channel {
                        match &outcome {
                            Ok(exec) => {
                                let size = serde_json::to_vec(&exec.output)
                                    .map(|bytes| bytes.len() as u64)
                                    .unwrap_or(0);
                                let _ = channel.send(ConnectorRuntimeEvent::ToolCallFinished {
                                    tool_call_id: exec.record.id.clone(),
                                    status: exec.record.status,
                                    is_error: Some(exec.is_error),
                                    size_bytes: size,
                                    mime_hints: Vec::new(),
                                    error: exec.record.error.clone(),
                                });
                            }
                            Err(error) => {
                                let _ = channel.send(ConnectorRuntimeEvent::ToolCallFinished {
                                    tool_call_id: call.tool_call_id.clone(),
                                    status: provider_core::schema::ToolCallStatus::Cancelled,
                                    is_error: Some(true),
                                    size_bytes: 0,
                                    mime_hints: Vec::new(),
                                    error: Some(error.clone()),
                                });
                            }
                        }
                    }
                    if let Some(ch) = provider_channel {
                        match outcome {
                            Ok(exec) => {
                                let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                                    request_id: request_id.to_string(),
                                    tool_call_id: exec.record.id,
                                    tool_name: tool_name.clone(),
                                    is_error: exec.is_error,
                                    error: exec.record.error,
                                });
                            }
                            Err(error) => {
                                let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                                    request_id: request_id.to_string(),
                                    tool_call_id: call.tool_call_id.clone(),
                                    tool_name: tool_name.clone(),
                                    is_error: true,
                                    error: Some(error),
                                });
                            }
                        }
                    }
                    continue;
                }
                // Count toward per-turn web caps whether Instant Answer is empty
                // or the call fails — each attempt burns a slot so binge-retries stop.
                if tool_name == agent_tools::WEB_SEARCH_TOOL {
                    *web_search_so_far = web_search_so_far.saturating_add(1);
                    self.note_outside(conversation_id, crate::chat_shell::OutsideKind::Web);
                } else if tool_name == agent_tools::WEB_FETCH_TOOL {
                    *web_fetch_so_far = web_fetch_so_far.saturating_add(1);
                    self.note_outside(conversation_id, crate::chat_shell::OutsideKind::Web);
                }
                if tool_name == agent_tools::WORKSPACE_WRITE_TOOL
                    || tool_name == agent_tools::WORKSPACE_EDIT_TOOL
                {
                    if let Some(ws) = workspace_config.as_ref() {
                        checkpoint_before_write(conversation_id, request_id, &ws.root).await;
                    }
                }
                let outcome = agent_tools::execute_builtin_tool(
                    &ctx,
                    &call.tool_call_id,
                    request_id,
                    &tool_name,
                    &call.arguments,
                )
                .await;
                // The connector tools a tool search found are declared from
                // the next round on (by the loop, see `load_found_tools`).
                if tool_name == agent_tools::SEARCH_TOOLS_TOOL {
                    if let Ok(exec) = &outcome {
                        if !exec.is_error {
                            found_tools.extend(
                                crate::connector_runtime::catalog::found_tool_definitions(
                                    &catalog,
                                    &exec.output,
                                ),
                            );
                        }
                    }
                }
                // Local search results are sources like a provider's hosted
                // search: show them in Activity and Sources, and save them so
                // a reloaded chat still has them.
                if tool_name == agent_tools::WEB_SEARCH_TOOL {
                    if let Ok(exec) = &outcome {
                        let sources = local_search_sources(&exec.output);
                        if !exec.is_error && !sources.is_empty() {
                            let event = ProviderEvent::SearchSources {
                                request_id: request_id.to_string(),
                                index: 0,
                                sources: serde_json::Value::Array(sources),
                                tool_call_id: Some(call.tool_call_id.clone()),
                            };
                            if let Err(e) = event_log::append_and_apply(
                                &state.db,
                                conversation_id,
                                request_id,
                                &event,
                            )
                            .await
                            {
                                warn!(request_id = %request_id, error = %e, "failed to save local search sources");
                            }
                            if let Some(ch) = provider_channel {
                                let _ = ch.send(event);
                            }
                        }
                    }
                }
                if let Some(channel) = runtime_channel {
                    match outcome {
                        Ok(exec) => {
                            if !exec.is_error && tool_output_created_document(&exec.output) {
                                created_this_round += 1;
                                *successful_creates_so_far =
                                    successful_creates_so_far.saturating_add(1);
                            }
                            if !exec.is_error && saves_writing(&tool_name) {
                                document_writes_succeeded += 1;
                            }
                            if !exec.is_error && tool_name == agent_tools::WRITE_SECTION_TOOL {
                                sections_written += 1;
                            }
                            let size = serde_json::to_vec(&exec.output)
                                .map(|bytes| bytes.len() as u64)
                                .unwrap_or(0);
                            let _ = channel.send(ConnectorRuntimeEvent::ToolCallFinished {
                                tool_call_id: exec.record.id.clone(),
                                status: exec.record.status,
                                is_error: Some(exec.is_error),
                                size_bytes: size,
                                mime_hints: Vec::new(),
                                error: exec.record.error.clone(),
                            });
                            // Emit tool execution finished event.
                            if let Some(ch) = provider_channel {
                                let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                                    request_id: request_id.to_string(),
                                    tool_call_id: exec.record.id.clone(),
                                    tool_name: tool_name.clone(),
                                    is_error: exec.is_error,
                                    error: exec.record.error.clone(),
                                });
                            }
                        }
                        Err(error) => {
                            let _ = channel.send(ConnectorRuntimeEvent::ToolCallFinished {
                                tool_call_id: call.tool_call_id.clone(),
                                status: provider_core::schema::ToolCallStatus::Failed,
                                is_error: Some(true),
                                size_bytes: 0,
                                mime_hints: Vec::new(),
                                error: Some(error.clone()),
                            });
                            // Emit tool execution finished event with error.
                            if let Some(ch) = provider_channel {
                                let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                                    request_id: request_id.to_string(),
                                    tool_call_id: call.tool_call_id.clone(),
                                    tool_name: tool_name.clone(),
                                    is_error: true,
                                    error: Some(error),
                                });
                            }
                        }
                    }
                } else if let Ok(exec) = outcome {
                    // No runtime channel (tests / single-path callers) — still
                    // count creates so turn clamps stay accurate.
                    if !exec.is_error && tool_output_created_document(&exec.output) {
                        created_this_round += 1;
                        *successful_creates_so_far = successful_creates_so_far.saturating_add(1);
                    }
                    if !exec.is_error && saves_writing(&tool_name) {
                        document_writes_succeeded += 1;
                    }
                    if !exec.is_error && tool_name == agent_tools::WRITE_SECTION_TOOL {
                        sections_written += 1;
                    }
                    if let Some(ch) = provider_channel {
                        let _ = ch.send(ProviderEvent::ToolExecutionFinished {
                            request_id: request_id.to_string(),
                            tool_call_id: exec.record.id.clone(),
                            tool_name: tool_name.clone(),
                            is_error: exec.is_error,
                            error: exec.record.error.clone(),
                        });
                    }
                }
                continue;
            }

            let Some(binding) = catalog.bindings.get(&tool_name) else {
                warn!(
                    request_id = %request_id,
                    tool_call_id = %call.tool_call_id,
                    tool_name = %tool_name,
                    "no tool binding found for provider tool"
                );
                continue;
            };
            let req = crate::connector_runtime::execution::ToolCallRequest {
                connector_version_id: &binding.connector_version_id,
                tool_call_id: &call.tool_call_id,
                request_id,
                tool_name: &binding.tool_name,
                arguments: &call.arguments,
                conversation_id: Some(conversation_id),
            };
            let sink = sink
                .clone()
                .unwrap_or_else(|| std::sync::Arc::new(|_| {}) as _);
            self.note_outside(conversation_id, crate::chat_shell::OutsideKind::Connector);
            let _ = crate::connector_runtime::execution::execute_tool_call_timed(
                state,
                runtime,
                &req,
                &sink,
                Some(user_wait_ms),
            )
            .await;
        }

        ToolRoundTally {
            documents_created: created_this_round,
            document_writes_succeeded,
            web_cap_refusals,
            sections_written,
            found_tools,
        }
    }

    /// The `list_scheduled_tasks` tool: what the Scheduled page lists, as the
    /// model needs it (the schedule as its spec, the next run, whether it is on).
    async fn execute_list_scheduled_tool(
        &self,
        state: &AppState,
        tool_call_id: &str,
        request_id: &str,
        arguments: &serde_json::Value,
    ) -> Result<agent_tools::AgentToolExecution, String> {
        let clip = |text: &str| -> String { text.chars().take(240).collect() };
        let items = crate::workflows::routines::list_scheduled(state).await?;
        let tasks: Vec<serde_json::Value> = items
            .iter()
            .map(|item| {
                serde_json::json!({
                    "name": item.name,
                    "kind": item.kind,
                    "instructions": item.task.as_deref().map(clip),
                    "schedule": item.schedule,
                    "trigger": item.trigger,
                    "enabled": item.enabled,
                    "next_run_at": item.next_run_at,
                })
            })
            .collect();
        let output = serde_json::json!({ "ok": true, "count": tasks.len(), "tasks": tasks });
        let completed = ToolCallRecord {
            id: tool_call_id.to_string(),
            tool_id: agent_tools::LIST_SCHEDULED_TASKS_TOOL.to_string(),
            request_id: request_id.to_string(),
            status: ToolCallStatus::Completed,
            arguments: Some(arguments.clone()),
            result: Some(output.clone()),
            error: None,
            approved_at: None,
            completed_at: Some(crate::time::now_iso8601()),
        };
        tool_calls::insert_tool_call(&state.db, &completed)
            .await
            .map_err(|e| e.to_string())?;
        tool_calls::insert_tool_result(&state.db, &state.encryption, tool_call_id, &output, false)
            .await
            .map_err(|e| e.to_string())?;
        Ok(agent_tools::AgentToolExecution {
            record: completed,
            output,
            is_error: false,
        })
    }

    /// Pause the agent loop for a native `ask_user` form (t1-2), or for the
    /// confirm card of `schedule_task`: the card travels as a single field of
    /// type `schedule_task` whose prompt is the call's arguments as JSON, and
    /// the renderer answers `{ ok, result }` with the words the model reads.
    /// The time spent waiting for the answer is added to `user_wait_ms`.
    #[allow(clippy::too_many_arguments)]
    async fn execute_ask_user_tool(
        &self,
        state: &AppState,
        tool_name: &str,
        tool_call_id: &str,
        request_id: &str,
        arguments: &serde_json::Value,
        provider_channel: Option<&EventSink<ProviderEvent>>,
        cancel: &CancellationToken,
        user_wait_ms: &std::sync::atomic::AtomicU64,
    ) -> Result<agent_tools::AgentToolExecution, String> {
        let is_schedule = tool_name == agent_tools::SCHEDULE_TASK_TOOL;
        let (title, fields) = if is_schedule {
            let title = arguments
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Scheduled task")
                .to_string();
            let draft = AskUserField {
                id: "draft".to_string(),
                prompt: arguments.to_string(),
                field_type: "schedule_task".to_string(),
                options: None,
            };
            (title, vec![draft])
        } else {
            let title = arguments
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Question")
                .to_string();
            let fields_val = arguments
                .get("fields")
                .cloned()
                .unwrap_or(serde_json::json!([]));
            let mut fields: Vec<AskUserField> =
                serde_json::from_value(fields_val).unwrap_or_default();
            if fields.is_empty() {
                return Err("ask_user requires at least one field".to_string());
            }
            if fields.len() > 4 {
                fields.truncate(4);
            }
            for field in &mut fields {
                if field.field_type != "text" && field.field_type != "choice" {
                    field.field_type = "text".to_string();
                }
            }
            (title, fields)
        };

        let pending = ToolCallRecord {
            id: tool_call_id.to_string(),
            tool_id: tool_name.to_string(),
            request_id: request_id.to_string(),
            status: ToolCallStatus::Pending,
            arguments: Some(arguments.clone()),
            result: None,
            error: None,
            approved_at: None,
            completed_at: None,
        };
        tool_calls::insert_tool_call(&state.db, &pending)
            .await
            .map_err(|e| e.to_string())?;

        if let Some(ch) = provider_channel {
            let _ = ch.send(ProviderEvent::AskUserRequested {
                request_id: request_id.to_string(),
                tool_call_id: tool_call_id.to_string(),
                title: title.clone(),
                fields: fields.clone(),
            });
        }

        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let mut guard = self
                .ask_user_pending
                .lock()
                .map_err(|_| "ask_user lock poisoned".to_string())?;
            guard.insert(
                tool_call_id.to_string(),
                PendingAskUser {
                    tx,
                    form: AskUserForm {
                        request_id: request_id.to_string(),
                        tool_call_id: tool_call_id.to_string(),
                        title: title.clone(),
                        fields: fields.clone(),
                    },
                },
            );
        }

        let waiting_since = std::time::Instant::now();
        let answers = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let _ = self.ask_user_pending.lock().map(|mut g| g.remove(tool_call_id));
                return Err("ask_user cancelled".to_string());
            }
            result = rx => {
                result.map_err(|_| "ask_user request was dropped".to_string())?
            }
        };
        user_wait_ms.fetch_add(
            waiting_since.elapsed().as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );

        if answers
            .get("cancelled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            tool_calls::update_tool_call_status(
                &state.db,
                tool_call_id,
                ToolCallStatus::Cancelled,
                Some("user dismissed ask_user"),
            )
            .await
            .map_err(|e| e.to_string())?;
            return Err("ask_user dismissed".to_string());
        }

        // A schedule_task card answers with the words the model reads and whether
        // the task was made.
        let schedule_result = if is_schedule {
            answers
                .get("result")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        } else {
            None
        };
        let is_error = is_schedule && answers.get("ok").and_then(|v| v.as_bool()) == Some(false);
        let mut content = format!("User answered \"{title}\":\n");
        if let Some(result) = schedule_result {
            content = result;
        } else if let Some(obj) = answers.as_object() {
            for (k, v) in obj {
                let val = v
                    .as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| v.to_string());
                content.push_str(&format!("- {k}: {val}\n"));
            }
        } else {
            content.push_str(&answers.to_string());
        }

        let result_value = serde_json::json!({
            "title": title,
            "answers": answers,
            "user_authored": true,
            "text": content,
        });

        // No reinjection check: these are the user's own words, not tool
        // output ("It should act as a cover page" is an answer, not an attack).

        let completed = ToolCallRecord {
            id: tool_call_id.to_string(),
            tool_id: tool_name.to_string(),
            request_id: request_id.to_string(),
            status: ToolCallStatus::Completed,
            arguments: Some(arguments.clone()),
            result: Some(result_value.clone()),
            error: None,
            approved_at: None,
            completed_at: Some(crate::time::now_iso8601()),
        };
        tool_calls::insert_tool_call(&state.db, &completed)
            .await
            .map_err(|e| e.to_string())?;
        tool_calls::insert_tool_result(
            &state.db,
            &state.encryption,
            tool_call_id,
            &result_value,
            is_error,
        )
        .await
        .map_err(|e| e.to_string())?;

        Ok(agent_tools::AgentToolExecution {
            record: completed,
            output: result_value,
            is_error,
        })
    }

    /// Run the `shell` tool in the chat's working folder (`chat_shell`).
    ///
    /// Needs Settings → Computer → "Let chats run commands", a working folder
    /// and the chat's command level above Off. A command that must ask shows
    /// a card ([`ProviderEvent::CommandApprovalRequested`]); the time spent
    /// waiting is added to `user_wait_ms`. Output streams to the row as
    /// [`ProviderEvent::CommandOutput`]. Stop (`cancel`) ends the command and
    /// everything it started.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_shell_tool(
        &self,
        state: &AppState,
        conversation_id: &str,
        request_id: &str,
        tool_call_id: &str,
        arguments: &serde_json::Value,
        provider_channel: Option<&EventSink<ProviderEvent>>,
        cancel: &CancellationToken,
        user_wait_ms: &std::sync::atomic::AtomicU64,
    ) -> Result<serde_json::Value, String> {
        use crate::browser::chat::{PromptAnswer, PromptKind};
        use crate::chat_shell::{self, CommandAskReason, CommandLevel, Decision};

        let settings = state.settings()?;
        if !settings
            .workflow_computer
            .as_ref()
            .is_some_and(|c| c.chat_commands)
        {
            return Err(
                "Commands are turned off. The user can turn them on in Settings, under Computer."
                    .to_string(),
            );
        }
        let conversation = conversations::get(&state.db, conversation_id)
            .await
            .map_err(|e| e.to_string())?;
        let level = conversation
            .as_ref()
            .map(conversations::chat_commands)
            .unwrap_or_default();
        if level == CommandLevel::Off {
            return Err("Commands are turned off for this chat.".to_string());
        }
        let Some(root) = resolve_workspace_root(conversation.as_ref(), &settings) else {
            return Err("This chat has no working folder, so commands can't run.".to_string());
        };
        let input: chat_shell::ShellInput = serde_json::from_value(arguments.clone())
            .map_err(|e| format!("The arguments don't fit the shell tool: {e}"))?;
        if input.command.trim().is_empty() {
            return Err("The command is empty.".to_string());
        }
        let root = std::path::PathBuf::from(root);
        let cwd = chat_shell::command_folder(&root, input.cwd.as_deref())?;
        let shell = chat_shell::find_shell()
            .ok_or_else(|| "No shell was found on this computer.".to_string())?;

        let prompt = BrowserPromptCtx {
            prompts: &self.browser_prompts,
            request_id,
            tool_call_id,
            call: Some((chat_shell::SHELL_TOOL, arguments)),
            channel: provider_channel,
            cancel,
            user_wait_ms,
        };
        // "Always allow" saves a rule for the folder; offered only where the
        // card asks because of the chat's level, internet or a missing sandbox.
        let folder = root.to_string_lossy().to_string();
        let rule_offer = chat_shell::suggested_rule(&input.command);
        // Full access runs outside the sandbox until the turn reads outside
        // content; checked once here so a card and its run agree.
        let imported = crate::imported_chat::holds(&state.db, conversation_id).await;
        let outside = || chat_shell::OutsideReads {
            imported,
            ..self.outside_read(conversation_id)
        };
        let free = chat_shell::runs_free(level, outside());
        let ask = |reason: CommandAskReason, internet: bool| {
            let prompt = &prompt;
            let offer = match reason {
                CommandAskReason::EveryCommand
                | CommandAskReason::NeedsInternet
                | CommandAskReason::NotSandboxed => rule_offer.clone(),
                _ => None,
            };
            let sandboxed = chat_shell::CAN_SANDBOX && !internet && !free;
            let folder = &folder;
            let event = ProviderEvent::CommandApprovalRequested {
                request_id: request_id.to_string(),
                tool_call_id: tool_call_id.to_string(),
                request: Box::new(provider_core::schema::CommandRequest {
                    command: input.command.clone(),
                    why: input.why.clone(),
                    cwd: cwd
                        .to_string_lossy()
                        .trim_start_matches(r"\\?\")
                        .to_string(),
                    shell: shell.label(),
                    reason,
                    sandboxed,
                    internet,
                    rule: offer.clone(),
                }),
            };
            async move {
                match prompt.wait(PromptKind::Action, event).await {
                    PromptAnswer::Action {
                        send: true,
                        remember,
                    } => {
                        if let (Some(_), Some(rule)) = (remember, offer) {
                            if let Err(e) = chat_shell::rules::change(folder, &rule, true) {
                                warn!(error = %e, "could not save a command rule");
                            }
                        }
                        true
                    }
                    _ => false,
                }
            }
        };
        const NOT_RUN: &str =
            "Not run: the user didn't allow this command. Don't run it again unless they ask.";

        let rules = chat_shell::rules::list(&folder);
        let decide = |internet: bool| {
            chat_shell::decide(chat_shell::Ask {
                level,
                command: &input.command,
                internet,
                outside: outside(),
                rules: &rules,
            })
        };
        if let Decision::Ask(reason) = decide(input.internet) {
            if !ask(reason, input.internet).await {
                return Err(NOT_RUN.to_string());
            }
        }
        let sandboxed = chat_shell::CAN_SANDBOX && !input.internet && !free;

        let run = |sandboxed: bool| {
            let output = live_output(provider_channel.cloned(), request_id, tool_call_id);
            let shell = &shell;
            let input = &input;
            let (root, cwd) = (&root, &cwd);
            async move {
                let outcome = chat_shell::run(
                    shell,
                    &input.command,
                    root,
                    cwd,
                    sandboxed,
                    input.timeout(),
                    cancel,
                    output.as_ref().map(|o| o.sink()),
                )
                .await;
                if let Some(output) = output {
                    output.flush();
                }
                outcome
            }
        };
        if !chat_shell::read_only(&input.command) {
            checkpoint_before_write(conversation_id, request_id, &root).await;
        }
        if input.background {
            let process = crate::chat_processes::start(crate::chat_processes::Start {
                conversation_id,
                shell: &shell,
                command: &input.command,
                folder: root.clone(),
                cwd: cwd.clone(),
                sandboxed,
            })?;
            process.settle(crate::chat_processes::FIRST_WAIT).await;
            let mut result = process.for_model();
            result["note"] = serde_json::Value::String(format!(
                "Started in the background as {id}. Read new output or stop it with {tool} (id \"{id}\"). It stops when the user stops it or quits {app}.",
                id = process.id,
                tool = crate::chat_processes::PROCESS_TOOL,
                app = crate::brand::app_name(),
            ));
            return Ok(result);
        }
        let mut outcome = run(sandboxed).await?;
        // It couldn't reach the network: offer it again with internet (a
        // rule may allow that without asking).
        let offline = outcome.sandboxed
            && outcome.exit_code != Some(0)
            && !outcome.timed_out
            && !outcome.stopped
            && chat_shell::looks_offline(&outcome.output);
        if offline && !cancel.is_cancelled() {
            let again = match decide(true) {
                Decision::Run { .. } => true,
                Decision::Ask(_) => ask(CommandAskReason::NeedsInternet, true).await,
            };
            if again {
                outcome = run(false).await?;
            }
        } else if outcome.failed_in_sandbox()
            && !cancel.is_cancelled()
            && ask(CommandAskReason::OutsideSandbox, false).await
        {
            outcome = run(false).await?;
        }
        {
            const TAIL: usize = 4000;
            let chars = outcome.output.chars().count();
            let output_tail: String = outcome
                .output
                .chars()
                .skip(chars.saturating_sub(TAIL))
                .collect();
            let event = ProviderEvent::CommandFinished {
                request_id: request_id.to_string(),
                tool_call_id: tool_call_id.to_string(),
                exit_code: outcome.exit_code,
                timed_out: outcome.timed_out,
                sandboxed: outcome.sandboxed,
                seconds: (outcome.duration.as_secs_f64() * 10.0).round() / 10.0,
                output_tail,
            };
            // Saved to the turn's log as well as sent: a finished turn is
            // drawn again from its log, and the row needs how it ended.
            if let Err(e) =
                event_log::append_and_apply(&state.db, conversation_id, request_id, &event).await
            {
                warn!(request_id = %request_id, error = %e, "failed to save how a command ended");
            }
            if let Some(channel) = provider_channel {
                let _ = channel.send(event);
            }
        }
        if outcome.stopped {
            return Err("Stopped: the user stopped the command.".to_string());
        }
        Ok(outcome.for_model())
    }

    /// Run a browser tool (`open_page`, `read_page`, and with the chat's
    /// "click and type" switch the action tools) in the chat's own tab.
    ///
    /// Needs Settings → Computer on and the chat's browser switch on; the
    /// result (or the error, as `Err`) is for the model. Actions that must
    /// ask show a card in the chat ([`ProviderEvent::BrowserApprovalRequested`]),
    /// and human checks and sign-ins a question
    /// ([`ProviderEvent::BrowserQuestionRequested`]); the time spent waiting
    /// is added to `user_wait_ms`. Stop (`cancel`) ends the call; the tab stays.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_browser_tool(
        &self,
        state: &AppState,
        conversation_id: &str,
        request_id: &str,
        tool_call_id: &str,
        name: &str,
        arguments: &serde_json::Value,
        provider_channel: Option<&EventSink<ProviderEvent>>,
        cancel: &CancellationToken,
        user_wait_ms: &std::sync::atomic::AtomicU64,
    ) -> Result<serde_json::Value, String> {
        use crate::browser::{act, chat, tools};

        let settings = state.settings()?;
        let computer = settings.workflow_computer.clone().unwrap_or_default();
        if !computer.enabled {
            return Err(
                "The browser is turned off. The user can turn it on in Settings, under Computer."
                    .to_string(),
            );
        }
        if !arguments.is_object() {
            return Err("The arguments should be a set of named values.".to_string());
        }
        let chat_browser = conversations::get(&state.db, conversation_id)
            .await
            .map_err(|e| e.to_string())?
            .map(|c| conversations::chat_browser(&c))
            .unwrap_or_default();
        if !chat_browser.use_browser {
            return Err("The browser is turned off for this chat.".to_string());
        }
        let mut chosen = chat::chat_browser_choice(computer.browser.as_deref())?;
        // The chat's own pace wins over the one in Settings.
        chosen.pace = chat_browser
            .pace
            .unwrap_or_else(|| crate::browser::pace::Pace::from_setting(computer.pace.as_deref()));
        let profile = crate::browser::launch::profile_dir(&state.paths.root);

        let prompt = BrowserPromptCtx {
            prompts: &self.browser_prompts,
            request_id,
            tool_call_id,
            call: Some((name, arguments)),
            channel: provider_channel,
            cancel,
            user_wait_ms,
        };
        let ask = |question: tools::BrowserAsk, decline: &'static str| -> tools::AskFuture<'_> {
            let prompt = &prompt;
            Box::pin(async move {
                let event = ProviderEvent::BrowserQuestionRequested {
                    request_id: request_id.to_string(),
                    tool_call_id: tool_call_id.to_string(),
                    question: question.text,
                    code: Some(question.code.to_string()),
                    params: question.params,
                    decline: decline.to_string(),
                };
                matches!(
                    prompt.wait(chat::PromptKind::Question, event).await,
                    chat::PromptAnswer::Question { go_on: true }
                )
            })
        };
        let approve = |request: provider_core::schema::BrowserRequest| -> act::ApproveFuture<'_> {
            let prompt = &prompt;
            Box::pin(async move {
                let offer = request.offer_site.clone();
                let event = ProviderEvent::BrowserApprovalRequested {
                    request_id: request_id.to_string(),
                    tool_call_id: tool_call_id.to_string(),
                    request: Box::new(request),
                };
                match prompt.wait(chat::PromptKind::Action, event).await {
                    chat::PromptAnswer::Action {
                        send: true,
                        remember,
                    } => {
                        let site = chat::remembered_site(remember.as_deref(), offer.as_deref());
                        if let Some(site) = &site {
                            if let Err(e) = conversations::add_chat_browser_site(
                                &state.db,
                                conversation_id,
                                site,
                            )
                            .await
                            {
                                warn!(error = %e, "could not add a site to the chat's browser list");
                            }
                        }
                        act::Approval::Go {
                            remember: site.is_some(),
                        }
                    }
                    _ => act::Approval::No(chat::NOT_ALLOWED.to_string()),
                }
            })
        };
        let secrets = || crate::browser::secrets::saved_secrets(state);
        let logins = || crate::browser::signins::logins(state);
        let imported = crate::imported_chat::holds(&state.db, conversation_id).await;
        let act_ctx = chat_browser.act.then(|| act::ActContext {
            approve: &approve,
            sites: chat_browser.sites.clone(),
            every_time: imported,
            secrets: &secrets,
            logins: &logins,
            read_before: None,
        });

        // A long wait before a page load shows on the tool's row, so the
        // call doesn't look stuck; the row clears it when the wait ends.
        let on_pause = |pause: Option<crate::browser::pace::Pause>| {
            let Some(channel) = provider_channel else {
                return;
            };
            let (host, seconds, slow_down) = match pause {
                Some(p) => (p.host, p.seconds, p.slow_down),
                None => (String::new(), 0, false),
            };
            let _ = channel.send(ProviderEvent::BrowserPausing {
                request_id: request_id.to_string(),
                tool_call_id: tool_call_id.to_string(),
                host,
                seconds,
                slow_down,
            });
        };

        self.browsers.start_sweeper();
        let browser = self.browsers.checkout(conversation_id);
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err("Stopped: the user stopped this browser call.".to_string()),
            result = browser.run_showing_pauses(
                name,
                arguments,
                &chosen,
                &profile,
                Some(&ask as &tools::AskFn<'_>),
                act_ctx.as_ref(),
                Some(&on_pause as &crate::browser::pace::OnPause<'_>),
            ) => result.map_err(|e| e.for_model()),
        };
        // Pauses the pace asked for are the browser's, not the agent's: they
        // don't count against the turn's time limit.
        user_wait_ms.fetch_add(
            browser.take_paced().as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        drop(browser);
        self.browsers.touch(conversation_id);
        let mut page = result?;
        crate::browser::look::store_screenshot(state, conversation_id, &mut page).await?;
        match crate::browser::download::store_download(state, conversation_id, &mut page, None)
            .await
        {
            Ok(Some(file)) => {
                let event = ProviderEvent::BrowserFileSaved {
                    request_id: request_id.to_string(),
                    tool_call_id: tool_call_id.to_string(),
                    file,
                };
                // Saved to the turn's log as well as sent: a finished turn is
                // drawn again from its log, and without it the card vanishes.
                if let Err(e) =
                    event_log::append_and_apply(&state.db, conversation_id, request_id, &event)
                        .await
                {
                    warn!(request_id = %request_id, error = %e, "failed to save the downloaded file's card");
                }
                if let Some(ch) = provider_channel {
                    let _ = ch.send(event);
                }
            }
            Ok(None) => {}
            Err(error) => {
                page["download"] = serde_json::Value::String(format!(
                    "The download finished but {error}, so nothing was kept."
                ));
            }
        }
        Ok(page)
    }

    /// Build a continuation `ProviderRequest` for the next provider round.
    /// This is the single guarded path that may inject tool output (after
    /// `validate_reinjection`) into a follow-up prompt.
    ///
    /// Tests and single-round helpers call this with the previous request's
    /// id. The agent loop uses [`Self::build_continuation_request_for_turn`] so
    /// tool rows and the assistant snapshot resolve against the canonical turn
    /// id while the HTTP request still mints a fresh `request_id`.
    pub async fn build_continuation_request(
        &self,
        state: &AppState,
        previous_request: &ProviderRequest,
        completed_calls: &[CompletedToolCall],
    ) -> Result<ProviderRequest, String> {
        self.build_continuation_request_for_turn(
            state,
            previous_request,
            completed_calls,
            &previous_request.request_id,
            None,
            None,
        )
        .await
    }

    pub async fn build_continuation_request_for_turn(
        &self,
        state: &AppState,
        previous_request: &ProviderRequest,
        completed_calls: &[CompletedToolCall],
        persist_request_id: &str,
        round_text: Option<&str>,
        round_reasoning: Option<&str>,
    ) -> Result<ProviderRequest, String> {
        let pool = &state.db;

        // Prefer this round's in-memory calls so a shared persist id does not
        // re-inject earlier rounds' tools. Fall back to listing by persist id
        // for tests that seed the DB and pass an empty slice.
        let records = if !completed_calls.is_empty() {
            let mut loaded = Vec::with_capacity(completed_calls.len());
            for call in completed_calls {
                match tool_calls::get_tool_call(pool, &state.encryption, &call.tool_call_id).await {
                    Ok(Some(record)) => loaded.push(record),
                    Ok(None) => loaded.push(ToolCallRecord {
                        id: call.tool_call_id.clone(),
                        tool_id: call.tool_id.clone().unwrap_or_else(|| call.name.clone()),
                        request_id: persist_request_id.to_string(),
                        status: ToolCallStatus::Completed,
                        arguments: Some(call.arguments.clone()),
                        result: None,
                        error: None,
                        approved_at: None,
                        completed_at: None,
                    }),
                    Err(e) => {
                        return Err(format!(
                            "failed to load tool call {}: {e}",
                            call.tool_call_id
                        ));
                    }
                }
            }
            loaded
        } else {
            tool_calls::list_tool_calls_by_request(pool, persist_request_id)
                .await
                .map_err(|e| format!("failed to list tool calls: {e}"))?
        };

        // 2–3. For each tool call, load redacted result, validate reinjection.
        let mut tool_result_parts: Vec<MessagePart> = Vec::new();
        let mut tool_call_meta: Vec<serde_json::Value> = Vec::new();
        // Parallel tuples for DB persistence — mirrors tool_call_meta but as
        // typed (String, String, Value) triplets for enrich_assistant_with_tool_calls.
        let mut tool_call_tuples: Vec<(String, String, serde_json::Value)> = Vec::new();
        // Pictures `look_at_page` took this round: shown after the results.
        let mut screenshots: Vec<(String, String)> = Vec::new();
        let mut downloads: Vec<crate::browser::download::Downloaded> = Vec::new();

        for record in &records {
            tool_call_tuples.push((
                record.id.clone(),
                record.tool_id.clone(),
                record.arguments.clone().unwrap_or(serde_json::Value::Null),
            ));
            tool_call_meta.push(serde_json::json!({
                "tool_call_id": record.id,
                "name": record.tool_id,
                "arguments": record.arguments,
            }));

            let result_content = match record.status {
                ToolCallStatus::Completed => {
                    match tool_calls::latest_tool_result(pool, &state.encryption, &record.id).await
                    {
                        Ok(Some((mut value, _is_error))) => {
                            if record.tool_id == crate::browser::look::LOOK_TOOL {
                                screenshots
                                    .extend(crate::browser::look::take_screenshot(&mut value));
                            }
                            if crate::browser::tools::is_browser_tool(&record.tool_id) {
                                downloads
                                    .extend(crate::browser::download::take_download(&mut value));
                            }
                            // Only ask_user (and the schedule_task card, whose words the
                            // app writes after the user's decision) writes `user_authored`;
                            // another tool's output claiming it is still checked.
                            let user_authored = (record.tool_id == agent_tools::ASK_USER_TOOL
                                || record.tool_id == agent_tools::SCHEDULE_TASK_TOOL)
                                && value
                                    .get("user_authored")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false);
                            let raw = if user_authored {
                                value
                                    .get("text")
                                    .and_then(|t| t.as_str())
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| value.to_string())
                            } else {
                                value.to_string()
                            };
                            // The user's own answers are not checked: they are not tool output.
                            match if user_authored {
                                Ok(())
                            } else {
                                validate_reinjection(&value)
                            } {
                                Ok(()) => raw,
                                Err(risk) => {
                                    warn!(
                                        tool_call_id = %record.id,
                                        risk = %risk.reason(),
                                        "tool output failed reinjection validation"
                                    );
                                    "Tool output blocked: content resembles a prompt injection attempt.".to_string()
                                }
                            }
                        }
                        _ => "Tool executed but no output was recorded.".to_string(),
                    }
                }
                ToolCallStatus::Failed => record
                    .error
                    .clone()
                    .unwrap_or_else(|| "Tool call failed.".to_string()),
                ToolCallStatus::Cancelled => "Tool call was cancelled by the user.".to_string(),
                _ => "Tool call did not complete.".to_string(),
            };

            // Truncate very long tool results to save context window space.
            // The cut backs off to a char boundary: a byte cut inside a
            // multi-byte character panicked the turn's task and left its
            // helpers "Working" forever.
            const MAX_TOOL_RESULT_CHARS: usize = 50_000;
            let result_content = if result_content.len() > MAX_TOOL_RESULT_CHARS {
                let mut truncated = result_content;
                truncated.truncate(truncated.floor_char_boundary(MAX_TOOL_RESULT_CHARS));
                truncated.push_str("\n\n[Tool output truncated at 50,000 characters]");
                truncated
            } else {
                result_content
            };

            let mut part_metadata = serde_json::json!({ "name": record.tool_id });
            if matches!(
                record.status,
                ToolCallStatus::Failed | ToolCallStatus::Cancelled
            ) {
                part_metadata["is_error"] = serde_json::json!(true);
            }

            tool_result_parts.push(MessagePart {
                id: format!("{}/tr-{}", previous_request.request_id, record.id),
                message_id: String::new(),
                index: tool_result_parts.len() as u32,
                kind: MessagePartKind::ToolResult,
                content: Some(result_content),
                mime_type: None,
                tool_call_id: Some(record.id.clone()),
                artifact_id: None,
                attachment_id: None,
                blob_ref: None,
                metadata: Some(part_metadata),
                created_at: crate::time::now_iso8601(),
            });
        }

        // 4. Persist tool-call metadata on the event-folded assistant message
        // so tool calls survive conversation reload (R1 of the Phase A plan).
        if !tool_call_tuples.is_empty() {
            match messages::get_message_id_by_request(pool, persist_request_id).await {
                Ok(Some(assistant_msg_id)) => {
                    if let Err(e) = messages::enrich_assistant_with_tool_calls(
                        pool,
                        &assistant_msg_id,
                        &tool_call_tuples,
                    )
                    .await
                    {
                        eprintln!("DEBUG_R1: enrich error: {}", e);
                        warn!(
                            request_id = %persist_request_id,
                            error = %e,
                            "failed to enrich assistant message with tool-call metadata"
                        );
                    }
                }
                Ok(None) => {
                    warn!(
                        request_id = %persist_request_id,
                        "no message row found for request; cannot enrich with tool-call metadata"
                    );
                }
                Err(e) => {
                    warn!(
                        request_id = %persist_request_id,
                        error = %e,
                        "failed to look up message for request"
                    );
                }
            }
        }

        // 5. Build assistant message parts for the continuation request.
        // The assistant message is already persisted by the event fold.
        // We build an in-memory version enriched with tool-call metadata
        // for the adapters to serialize correctly.
        let turn_now = crate::time::now_iso8601();
        let mut assistant_parts: Vec<MessagePart> = Vec::new();

        // This round's reasoning goes first, as a reasoning part: adapters that
        // replay reasoning (DeepSeek) send it in their own field, and the rest
        // leave it out, as they always have.
        if let Some(reasoning) = round_reasoning.filter(|s| !s.is_empty()) {
            assistant_parts.push(MessagePart {
                id: format!("{persist_request_id}/round-reasoning-{}", Uuid::new_v4()),
                message_id: String::new(),
                index: 0,
                kind: MessagePartKind::Reasoning,
                content: Some(reasoning.to_string()),
                mime_type: None,
                tool_call_id: None,
                artifact_id: None,
                attachment_id: None,
                blob_ref: None,
                metadata: None,
                created_at: turn_now.clone(),
            });
        }

        // Prefer this round's streamed text so a shared persist identity does
        // not re-inject earlier rounds into the next provider prompt.
        if let Some(text) = round_text.filter(|s| !s.is_empty()) {
            assistant_parts.push(MessagePart {
                id: format!("{persist_request_id}/round-text-{}", Uuid::new_v4()),
                message_id: String::new(),
                index: assistant_parts.len() as u32,
                kind: MessagePartKind::Text,
                content: Some(text.to_string()),
                mime_type: None,
                tool_call_id: None,
                artifact_id: None,
                attachment_id: None,
                blob_ref: None,
                metadata: None,
                created_at: turn_now.clone(),
            });
        } else if let Ok(Some(snapshot)) =
            messages::snapshot_view_for_request(pool, persist_request_id).await
        {
            for part in &snapshot.parts {
                if matches!(
                    part.kind,
                    MessagePartKind::Text | MessagePartKind::Reasoning
                ) {
                    if let Some(ref content) = part.content {
                        if !content.is_empty() {
                            assistant_parts.push(MessagePart {
                                id: part.id.clone(),
                                message_id: String::new(),
                                index: assistant_parts.len() as u32,
                                kind: part.kind.clone(),
                                content: Some(content.clone()),
                                mime_type: None,
                                tool_call_id: None,
                                artifact_id: None,
                                attachment_id: None,
                                blob_ref: None,
                                metadata: None,
                                created_at: turn_now.clone(),
                            });
                        }
                    }
                }
            }
        }

        // Add ToolCall-kind parts (one per tool call) so the adapters can
        // serialize them directly without digging into metadata.
        for tc in &tool_call_meta {
            let tc_id = tc
                .get("tool_call_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let tc_name = tc.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let tc_args = tc
                .get("arguments")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let idx = assistant_parts.len() as u32;
            assistant_parts.push(MessagePart {
                id: format!("{}/tc-{}", previous_request.request_id, tc_id),
                message_id: String::new(),
                index: idx,
                kind: MessagePartKind::ToolCall,
                content: Some(tc_args.to_string()),
                mime_type: None,
                tool_call_id: Some(tc_id.to_string()),
                artifact_id: None,
                attachment_id: None,
                blob_ref: None,
                metadata: Some(serde_json::json!({"name": tc_name})),
                created_at: turn_now.clone(),
            });
        }

        // 5–6. Persist the tool message for transcript reload.
        // (The assistant message is already persisted by the event fold.)
        let tool_msg_id = Uuid::new_v4().to_string();

        if !tool_result_parts.is_empty() {
            let msg = Message {
                id: tool_msg_id.clone(),
                conversation_id: previous_request.conversation_id.clone(),
                role: MessageRole::Tool,
                author_label: None,
                provider_message_id: None,
                request_id: None,
                interrupted_at: None,
                metadata: None,
                parts: tool_result_parts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let mut part = p.clone();
                        part.message_id = tool_msg_id.clone();
                        part.index = i as u32;
                        part
                    })
                    .collect(),
                created_at: turn_now.clone(),
            };
            let _ = messages::insert_message(pool, &msg).await;
        }

        // 7. Build the continuation ProviderRequest with fresh request_id.
        let assistant_msg_id = format!("{}/assistant", previous_request.request_id);
        let mut continuation_messages = previous_request.messages.clone();

        if !assistant_parts.is_empty() {
            continuation_messages.push(Message {
                id: assistant_msg_id.clone(),
                conversation_id: previous_request.conversation_id.clone(),
                role: MessageRole::Assistant,
                author_label: None,
                provider_message_id: None,
                request_id: None,
                interrupted_at: None,
                metadata: None,
                parts: assistant_parts
                    .into_iter()
                    .enumerate()
                    .map(|(i, mut p)| {
                        p.index = i as u32;
                        p.message_id = assistant_msg_id.clone();
                        p
                    })
                    .collect(),
                created_at: turn_now.clone(),
            });
        }

        if !tool_result_parts.is_empty() {
            continuation_messages.push(Message {
                id: tool_msg_id.clone(),
                conversation_id: previous_request.conversation_id.clone(),
                role: MessageRole::Tool,
                author_label: None,
                provider_message_id: None,
                request_id: None,
                interrupted_at: None,
                metadata: None,
                parts: tool_result_parts
                    .into_iter()
                    .enumerate()
                    .map(|(i, mut p)| {
                        p.index = i as u32;
                        p.message_id = tool_msg_id.clone();
                        p
                    })
                    .collect(),
                created_at: turn_now.clone(),
            });
        }

        if !screenshots.is_empty() {
            continuation_messages.push(crate::browser::look::screenshot_message(
                &format!("{}/screenshots", previous_request.request_id),
                &previous_request.conversation_id,
                &screenshots,
                &turn_now,
            ));
        }
        crate::browser::look::fade_old_screenshots(&mut continuation_messages);
        if !downloads.is_empty() {
            continuation_messages.push(crate::browser::download::download_message(
                &format!("{}/downloads", previous_request.request_id),
                &previous_request.conversation_id,
                &downloads,
                &turn_now,
            ));
        }

        Ok(ProviderRequest {
            request_id: Uuid::new_v4().to_string(),
            conversation_id: previous_request.conversation_id.clone(),
            model_id: previous_request.model_id.clone(),
            messages: continuation_messages,
            system_prompt: previous_request.system_prompt.clone(),
            developer_prompt: previous_request.developer_prompt.clone(),
            attachments: previous_request.attachments.clone(),
            tool_definitions: previous_request.tool_definitions.clone(),
            generation_controls: previous_request.generation_controls.clone(),
            response_format: previous_request.response_format.clone(),
            // Continuation rounds carry forward the original turn's web-search
            // intent. `web_search` is a per-turn, per-request knob; if the
            // user enabled search for the first round, the agent loop should
            // not silently drop it on continuation rounds.
            web_search: previous_request.web_search.clone(),
            continue_message_id: None,
        })
    }

    /// The next section of the draft written in this chat when a draft turn
    /// should keep going (see [`next_draft_section`]). `None` for any other
    /// chat, and when the draft cannot be read.
    /// With `wrote_this_turn` false, only a draft nobody has started yet
    /// continues (see [`unstarted_draft_section`]).
    async fn draft_section_to_continue(
        &self,
        state: &AppState,
        conversation_id: &str,
        continuations_used: usize,
        wrote_this_turn: bool,
    ) -> Option<String> {
        match drafts::load_by_conversation(&state.db, &state.encryption, conversation_id).await {
            Ok(Some(draft)) if wrote_this_turn => next_draft_section(
                draft.stage,
                &draft.outline,
                &draft.markdown,
                continuations_used,
            ),
            Ok(Some(draft)) => unstarted_draft_section(
                draft.stage,
                &draft.outline,
                &draft.markdown,
                continuations_used,
            ),
            Ok(None) => None,
            Err(e) => {
                warn!(error = %e, "could not read the draft to continue it");
                None
            }
        }
    }

    /// Persist a mid-turn steering user message and append it to the in-flight
    /// provider request (t1-2). Keeps the agent turn's canonical persist id;
    /// mints a fresh HTTP `request_id` for the next provider round.
    #[allow(clippy::too_many_arguments)]
    async fn apply_steer_message(
        state: &AppState,
        conversation_id: &str,
        turn_request_id: &str,
        current_request: &mut ProviderRequest,
        text: &str,
        channel: &EventSink<ProviderEvent>,
        round: u32,
        total_rounds: u32,
    ) -> Result<(), String> {
        let _ = channel.send(ProviderEvent::AgentPhase {
            request_id: turn_request_id.to_string(),
            label: "Steering".to_string(),
            round,
            total_rounds,
            sub_phase: "steering".to_string(),
        });

        let now = crate::time::now_iso8601();
        let msg_id = Uuid::new_v4().to_string();
        let user_msg = Message {
            id: msg_id.clone(),
            conversation_id: conversation_id.to_string(),
            role: MessageRole::User,
            author_label: None,
            provider_message_id: None,
            request_id: None,
            interrupted_at: None,
            metadata: Some(serde_json::json!({ "steer": true })),
            parts: vec![MessagePart {
                id: format!("{msg_id}/text"),
                message_id: msg_id.clone(),
                index: 0,
                kind: MessagePartKind::Text,
                content: Some(text.to_string()),
                mime_type: None,
                tool_call_id: None,
                artifact_id: None,
                attachment_id: None,
                blob_ref: None,
                metadata: None,
                created_at: now.clone(),
            }],
            created_at: now,
        };
        messages::persist_request_messages(&state.db, std::slice::from_ref(&user_msg))
            .await
            .map_err(|e| e.to_string())?;
        conversations::touch(&state.db, conversation_id)
            .await
            .map_err(|e| e.to_string())?;
        current_request.messages.push(user_msg);
        current_request.request_id = Uuid::new_v4().to_string();
        Ok(())
    }

    /// Run a multi-round agent turn when the request includes tool definitions.
    /// Enforces guardrails (max_steps, wall-clock budget) and coordinates rounds
    /// until no further tool calls are requested or a terminal condition occurs.
    ///
    /// For Phase A MVP, when tool calls are detected the loop currently stops
    /// after the first round that requests tools, because tool execution and
    /// continuation building are implemented in subsequent steps. The skeleton
    /// establishes the control flow and guardrails.
    pub async fn run_agent_turn(
        &self,
        state: &AppState,
        runtime: &crate::connector_runtime::ConnectorRuntimeManager,
        initial_request: ProviderRequest,
        channel: impl Into<EventSink<ProviderEvent>>,
        runtime_channel: impl Into<EventSink<ConnectorRuntimeEvent>>,
    ) -> Result<StreamHandle, String> {
        self.run_agent_turn_with(
            state,
            runtime,
            initial_request,
            channel,
            runtime_channel,
            None,
        )
        .await
    }

    /// [`Self::run_agent_turn`] against `provider_override` rather than the
    /// active provider (see [`Self::start_chat_stream_with`]).
    pub async fn run_agent_turn_with(
        &self,
        state: &AppState,
        runtime: &crate::connector_runtime::ConnectorRuntimeManager,
        initial_request: ProviderRequest,
        channel: impl Into<EventSink<ProviderEvent>>,
        runtime_channel: impl Into<EventSink<ConnectorRuntimeEvent>>,
        provider_override: Option<&str>,
    ) -> Result<StreamHandle, String> {
        self.run_agent_turn_opts(
            state,
            runtime,
            initial_request,
            channel,
            runtime_channel,
            provider_override,
            TurnOptions::default(),
        )
        .await
    }

    /// [`Self::run_agent_turn_with`] with `options`. The conversation's turn
    /// is taken first (refused in plain words when something else holds it)
    /// and held until this returns, on every path.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_agent_turn_opts(
        &self,
        state: &AppState,
        runtime: &crate::connector_runtime::ConnectorRuntimeManager,
        mut initial_request: ProviderRequest,
        channel: impl Into<EventSink<ProviderEvent>>,
        runtime_channel: impl Into<EventSink<ConnectorRuntimeEvent>>,
        provider_override: Option<&str>,
        options: TurnOptions<'_>,
    ) -> Result<StreamHandle, String> {
        let channel: EventSink<ProviderEvent> = channel.into();
        let runtime_channel: EventSink<ConnectorRuntimeEvent> = runtime_channel.into();
        let conversation_id = initial_request.conversation_id.clone();

        // One turn per conversation: a second chat message, or a workflow's
        // update, must not interleave with a turn in progress. Taken before
        // anything is persisted so a refused message leaves no trace.
        let _turn = match options.held {
            Some(held) if held.conversation_id == conversation_id => None,
            Some(_) => {
                return Err(
                    "The turn held for this update belongs to another conversation.".to_string(),
                )
            }
            None => Some(
                self.try_begin_turn(&conversation_id, TurnOwner::Chat)
                    .map_err(|holder| holder.busy_message(&TurnOwner::Chat))?,
            ),
        };
        self.outside_reads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&conversation_id);

        // Refuse a cloud provider under `local_only` before anything is
        // persisted or sent — the same rule the single-round path applies.
        {
            let settings = state.settings()?;
            let provider_id = provider_override
                .map(str::to_string)
                .unwrap_or_else(|| settings.active_provider.clone());
            let adapter = (self.adapter_resolver)(&provider_id)
                .ok_or_else(|| format!("Unknown provider: {provider_id}"))?;
            ensure_provider_allowed(&settings, adapter.as_ref(), &provider_id)?;
        }

        // Ensure conversation and persist the initial user/system/developer messages
        // exactly once for the whole turn (mirrors the single-round path).
        let pool = state.db.clone();
        conversations::ensure_exists(&pool, &conversation_id)
            .await
            .map_err(|e| e.to_string())?;
        messages::persist_request_messages(&pool, &initial_request.messages)
            .await
            .map_err(|e| e.to_string())?;
        // A continued reply: checked (its history is already saved, so the
        // line above saved nothing), given the reply's request id and the
        // app's request (never saved), and reopened.
        let continuation = self
            .start_continuation(state, &mut initial_request, &channel)
            .await?;
        // A chat turn with the browser is told how to use it (a workflow
        // step's own browser note comes from its runner).
        if options.step_tools.is_none() {
            add_browser_system_note(&mut initial_request);
        }
        let request_id = if initial_request.request_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            initial_request.request_id.clone()
        };
        conversations::touch(&pool, &conversation_id)
            .await
            .map_err(|e| e.to_string())?;

        let (cancel, mut steer_rx) =
            self.register_stream_with_steer(&request_id, Some(&conversation_id))?;
        // A steer drops the approvals still waiting: a helper's only its own,
        // so its siblings' prompts stay open.
        let deny_pending = || {
            if options.queue_rounds {
                runtime.deny_pending_in(&conversation_id);
            } else {
                runtime.deny_all_pending();
            }
        };

        let guardrails = state.settings().map_err(|e| e.to_string())?.agent;
        let max_steps = guardrails.max_steps as usize;
        let wall_clock_secs = guardrails.wall_clock_budget_secs;
        let mut deadline = TurnDeadline::new(
            tokio::time::Instant::now(),
            std::time::Duration::from_secs(wall_clock_secs as u64),
        );
        // True while the model is building a document in parts: its last
        // document call said more calls would follow.
        let mut building_document = false;
        // Writing: sections this turn wrote, and the rounds the app added to
        // ask for the next one after the model stopped. Each added round also
        // adds a step, so a long draft is not cut off by the step limit for
        // rounds the model did not ask for.
        let mut sections_written_this_turn: u32 = 0;
        let mut draft_continuations: usize = 0;
        let mut step_limit = max_steps;
        // The app sent this turn's message (Writing's "Write the draft from
        // the outline"), not the user: a reply that writes nothing is then a
        // failure to write, where a typed question's is an answer.
        let app_sent_turn = last_user_text(&initial_request).starts_with(APP_PROMPT_MARK);

        let active_model_id = initial_request.model_id.clone();
        let mut current_request = initial_request;
        current_request.request_id = request_id.clone();
        // A continued reply's first round joins its text onto the cut-off
        // block. Kept until a round has written text or called a tool, so a
        // retried first round still joins.
        let mut continuing = continuation;
        let mut ended_with_pending_tools = false;
        let mut cumulative_usage: Option<provider_core::schema::ProviderUsage> = None;
        let mut successful_document_creates: u32 = 0;
        // Whether this turn already asked the model to rebuild a cut-off
        // document in parts; a second cut-off ends the turn.
        let mut output_limit_recovery_used = false;
        // Whether this turn already retried a round that spent its whole output
        // limit on reasoning, with low reasoning effort.
        let mut reasoning_retry_used = false;
        // Whether this turn already retried a document round whose stream went
        // idle until the provider gave up, asking for the work in parts.
        let mut idle_timeout_retry_used = false;
        // Phase label for the next round when it is a retry.
        let mut next_round_label: Option<&'static str> = None;
        let mut web_search_calls: u32 = 0;
        let mut web_fetch_calls: u32 = 0;
        // Rounds in a row whose every call was refused by a web cap.
        let mut web_cap_only_rounds: u32 = 0;
        let search_cap = max_web_searches_per_turn(
            state
                .settings()
                .map(|s| s.web_search.local_backend)
                .unwrap_or_default(),
        );

        // Exactly one terminal event reaches the UI per turn, emitted after the
        // loop so the cumulative usage lands first. `terminal` holds the event
        // still owed; `terminal_forwarded` records the case where a round has
        // already sent one itself (rounds forward `Error` immediately, since an
        // errored round ends the turn).
        let mut terminal: Option<ProviderEvent> = None;
        let mut terminal_forwarded = false;
        // How often each document has been read this turn (see
        // `REPEAT_READ_LIMIT`).
        let mut document_reads: HashMap<String, usize> = HashMap::new();

        let mut wrapped_up = false;
        let mut next_step = 0usize;
        while next_step < step_limit {
            let step = next_step;
            next_step += 1;
            if cancel.is_cancelled() {
                break;
            }
            if deadline.expired(tokio::time::Instant::now()) {
                // Terminal error, emitted below so it lands after the usage total.
                terminal = Some(ProviderEvent::Error {
                    request_id: request_id.clone(),
                    error: turn_time_limit_error(wall_clock_secs, building_document),
                });
                break;
            }
            if options
                .ceiling
                .is_some_and(|at| tokio::time::Instant::now() >= at)
            {
                terminal = Some(ceiling_error(&request_id));
                break;
            }

            // Apply any steer that arrived between steps before starting a round.
            while let Ok(text) = steer_rx.try_recv() {
                deny_pending();
                if let Err(e) = Self::apply_steer_message(
                    state,
                    &conversation_id,
                    &request_id,
                    &mut current_request,
                    &text,
                    &channel,
                    (step + 1) as u32,
                    step_limit as u32,
                )
                .await
                {
                    warn!(request_id = %request_id, error = %e, "failed to apply steer");
                }
            }
            // An agent near its token limit is told once to answer now. Its
            // tools stay offered: some providers refuse a history of tool
            // calls without them.
            if let Some(wrap) = options.wrap_up {
                if !wrapped_up && wrap.due.is_cancelled() {
                    wrapped_up = true;
                    if let Err(e) = Self::apply_steer_message(
                        state,
                        &conversation_id,
                        &request_id,
                        &mut current_request,
                        WrapUp::MESSAGE,
                        &channel,
                        (step + 1) as u32,
                        step_limit as u32,
                    )
                    .await
                    {
                        warn!(request_id = %request_id, error = %e, "failed to ask the agent to wrap up");
                    }
                }
            }

            // Emit agent phase event before each provider round.
            let total = step_limit as u32;
            let round_num = (step + 1) as u32;
            // A retry names itself for the whole round it starts; a label sent
            // from the retry branch was replaced by "Continuing" at once.
            let label = next_round_label
                .take()
                .unwrap_or(if step == 0 { "Thinking" } else { "Continuing" })
                .to_string();
            let sub_phase = "thinking".to_string();
            let _ = channel.send(ProviderEvent::AgentPhase {
                request_id: request_id.clone(),
                label,
                round: round_num,
                total_rounds: total,
                sub_phase,
            });

            // A helper's round waits for its provider's slot (a local model
            // serves one request at a time), held until the round is over.
            let slot = if options.queue_rounds {
                // Boxed: this function's frame is large in a debug build, and
                // helpers' turns nest.
                let waited = Box::pin(self.wait_for_slot(
                    state,
                    provider_override,
                    &cancel,
                    options.ceiling,
                ))
                .await;
                match waited {
                    Ok(slot) => slot,
                    Err(SlotWait::Cancelled) => break,
                    Err(SlotWait::Ceiling) => {
                        terminal = Some(ceiling_error(&request_id));
                        break;
                    }
                }
            } else {
                None
            };

            // Soft-cancel for this round only — steer cancels the child without
            // ending the turn; hard cancel cancels the parent and ends it.
            let round_cancel = cancel.child_token();
            let round_fut = self.run_provider_round(
                state,
                current_request.clone(),
                channel.clone(),
                round_cancel.clone(),
                CompletionDelivery::Deferred,
                ProviderRoundBind {
                    persist_request_id: &request_id,
                    release_active: false,
                    provider_override,
                    continuing: continuing.as_ref(),
                },
            );
            let mut steered_during_round: Option<String> = None;
            let outcome = tokio::select! {
                biased;
                text = steer_rx.recv() => {
                    if let Some(text) = text {
                        round_cancel.cancel();
                        deny_pending();
                        steered_during_round = Some(text);
                    }
                    // Drop the in-flight round by exiting select; collect a
                    // minimal aborted outcome so the loop can inject steer.
                    RoundOutcome { aborted: true, ..Default::default() }
                }
                // No deadline on the round itself. The budget bounds how long the
                // loop keeps *starting* work (checked at the top of each step);
                // it used to also cut off a round in flight, which killed
                // reasoning models mid-stream — 300s of visible thinking, then
                // an error and nothing to show for it. A round that is still
                // producing output is the one thing the budget should not
                // interrupt. Silence is bounded separately: the transport ends a
                // stream that sends nothing for `SSE_IDLE_TIMEOUT`, and output
                // length by the request's `max_tokens`.
                outcome = round_fut => outcome,
                // The ceiling is the one limit that does cut a round off.
                () = reached(options.ceiling) => {
                    round_cancel.cancel();
                    RoundOutcome { aborted: true, ..Default::default() }
                }
            };
            // The provider's next request may start (another helper's).
            drop(slot);
            // Web content the provider fetched counts like our own web reads:
            // commands after it ask, and Full access drops to the sandbox.
            if outcome.hosted_web {
                self.note_outside(&conversation_id, crate::chat_shell::OutsideKind::Web);
            }
            // Once a continued reply's round has written or called anything,
            // later rounds are rounds of their own.
            if outcome.produced_text || !outcome.completed_tool_calls.is_empty() {
                continuing = None;
            }

            if deadline.expired(tokio::time::Instant::now()) {
                info!(
                    request_id = %request_id,
                    step,
                    budget_secs = wall_clock_secs,
                    "provider round finished past the wall-clock budget; no further rounds will start"
                );
            }

            if outcome.listener_closed {
                info!(
                    request_id = %request_id,
                    step,
                    "the turn's listener is gone; no further rounds will start"
                );
                break;
            }

            if let Some(text) = steered_during_round.take() {
                if let Err(e) = Self::apply_steer_message(
                    state,
                    &conversation_id,
                    &request_id,
                    &mut current_request,
                    &text,
                    &channel,
                    round_num,
                    total,
                )
                .await
                {
                    warn!(request_id = %request_id, error = %e, "failed to apply steer");
                }
                continue;
            }

            if cancel.is_cancelled() {
                break;
            }

            if outcome.aborted {
                // Soft abort without a steer message. A closed listener is
                // handled above; treat this like cancel if the parent fired,
                // otherwise continue.
                if cancel.is_cancelled() {
                    break;
                }
                continue;
            }

            let mut outcome = outcome;

            // Accumulate usage across rounds.
            if let Some(ref round_usage) = outcome.usage {
                cumulative_usage = Some(match cumulative_usage.take() {
                    Some(acc) => provider_core::schema::ProviderUsage {
                        input_tokens: acc
                            .input_tokens
                            .zip(round_usage.input_tokens)
                            .map(|(a, b)| a + b)
                            .or(acc.input_tokens.or(round_usage.input_tokens)),
                        output_tokens: acc
                            .output_tokens
                            .zip(round_usage.output_tokens)
                            .map(|(a, b)| a + b)
                            .or(acc.output_tokens.or(round_usage.output_tokens)),
                        cache_tokens: acc
                            .cache_tokens
                            .zip(round_usage.cache_tokens)
                            .map(|(a, b)| a + b)
                            .or(acc.cache_tokens.or(round_usage.cache_tokens)),
                        cache_read_tokens: acc
                            .cache_read_tokens
                            .zip(round_usage.cache_read_tokens)
                            .map(|(a, b)| a + b)
                            .or(acc.cache_read_tokens.or(round_usage.cache_read_tokens)),
                        cache_write_tokens: acc
                            .cache_write_tokens
                            .zip(round_usage.cache_write_tokens)
                            .map(|(a, b)| a + b)
                            .or(acc.cache_write_tokens.or(round_usage.cache_write_tokens)),
                        cost_hint: round_usage.cost_hint.clone(),
                    },
                    None => round_usage.clone(),
                });
            }

            // The round withheld its `MessageComplete`; carry it forward. If the
            // loop continues, the next round's replaces it, so what survives is
            // the completion of whichever round turned out to be last.
            if outcome.completion_event.is_some() {
                terminal = outcome.completion_event;
            }

            if let Some(err) = outcome.error_message.take() {
                let offers_patching = current_request
                    .tool_definitions
                    .iter()
                    .any(|tool| tool.name == agent_tools::PATCH_DOCUMENT_TOOL);
                if is_idle_timeout(&err) && offers_patching && !idle_timeout_retry_used {
                    // The provider gave up on a silent stream — live, a model
                    // writing a long document in one tool call sent nothing for
                    // two minutes and OpenRouter ended it. Ask for the same
                    // work in parts, each short enough to arrive in time.
                    idle_timeout_retry_used = true;
                    info!(
                        request_id = %request_id,
                        step,
                        error = %err,
                        "provider stream went idle on a document turn; retrying in parts"
                    );
                    let prompt = current_request.developer_prompt.take().unwrap_or_default();
                    current_request.developer_prompt = Some(
                        [prompt.as_str(), BUILD_IN_PARTS_AFTER_TIMEOUT]
                            .iter()
                            .filter(|part| !part.is_empty())
                            .copied()
                            .collect::<Vec<_>>()
                            .join("\n\n"),
                    );
                    next_round_label = Some("Retrying in parts");
                    continue;
                }
                warn!(request_id = %request_id, step, error = %err, "agent turn aborted due to round error");
                if let Some(error) = outcome.withheld_error.take() {
                    let error = if is_idle_timeout(&error.message) && offers_patching {
                        provider_core::schema::ProviderError {
                            provider_code: Some(IDLE_TIMEOUT_CODE.to_string()),
                            message: idle_timeout_message(&error.message),
                            retryable: error.retryable,
                        }
                    } else {
                        error
                    };
                    let event = ProviderEvent::Error {
                        request_id: request_id.clone(),
                        error,
                    };
                    // The round did not persist it; the reloaded turn should
                    // still end on the error the user saw.
                    let _ =
                        event_log::append_and_apply(&pool, &conversation_id, &request_id, &event)
                            .await;
                    terminal = Some(event);
                } else {
                    match terminal_event_for_round_error(&request_id, err, outcome.error_forwarded)
                    {
                        Some(event) => terminal = Some(event),
                        None => terminal_forwarded = true,
                    }
                }
                break;
            }

            let (runnable, undeclared) = partition_declared_tool_calls(
                std::mem::take(&mut outcome.completed_tool_calls),
                &current_request.tool_definitions,
            );
            for call in &undeclared {
                // A provider-hosted search reports itself as an undeclared
                // `web_search` call: a record of work already done, expected on
                // every hosted-search turn, so not worth a warning.
                if current_request.web_search.is_some() && call.name == "web_search" {
                    debug!(
                        request_id = %request_id,
                        step,
                        tool_call_id = %call.tool_call_id,
                        "hosted web search record; nothing to run"
                    );
                    continue;
                }
                warn!(
                    request_id = %request_id,
                    step,
                    tool = %call.name,
                    tool_call_id = %call.tool_call_id,
                    "ignoring a completed tool call this request never declared"
                );
            }

            // A round can end cleanly and still leave the user with nothing: no
            // text, and every tool call it made discarded as undeclared. The
            // check below reads an empty runnable list as "the assistant
            // produced a final answer", which is true when the model answered
            // and false here — so this turn would finalize on a blank bubble
            // with `stop` and no error, the exact shape the in-band error branch
            // in `adapters/openai.rs` already exists to prevent.
            // A call whose name is not a tool name at all — markup from the
            // model's own call syntax, as in
            // `werkzeug\n</think><tool_call>current_time` — means the model
            // broke mid-reply. Live, "tic tac
            // toe" said "Here's a complete game…", made that call, and the
            // turn ended there: no game, no error. Say so, so Retry is offered.
            if runnable.is_empty() && undeclared.iter().any(|call| !is_tool_name(&call.name)) {
                warn!(
                    request_id = %request_id,
                    step,
                    "round ended on a malformed tool call; reporting instead of ending silently"
                );
                terminal = Some(ProviderEvent::Error {
                    request_id: request_id.clone(),
                    error: provider_core::schema::ProviderError {
                        provider_code: None,
                        message: MALFORMED_CALL_MESSAGE.to_string(),
                        retryable: false,
                    },
                });
                break;
            }

            if round_produced_nothing(outcome.produced_text, &runnable, &undeclared) {
                warn!(
                    request_id = %request_id,
                    step,
                    dropped = undeclared.len(),
                    "turn produced no text and no runnable tool calls; reporting instead of ending silently"
                );
                terminal = Some(ProviderEvent::Error {
                    request_id: request_id.clone(),
                    error: provider_core::schema::ProviderError {
                        provider_code: None,
                        message: empty_turn_message(&undeclared),
                        retryable: false,
                    },
                });
                break;
            }

            // A response that ran out of output tokens is not a finished one.
            // A tool call it left half-written would reach the tool as
            // unreadable arguments — for a document, a "missing field" error
            // and a lost document — and a round with nothing to show would
            // end on a blank bubble. Say what happened instead. A round whose
            // calls all completed before the limit carries on as usual.
            //
            // The stop reason and the token count are not always there to go
            // on — a provider can say `stop`, and its default limit is unknown
            // unless the user set one. Arguments that end in the middle of a
            // JSON value on a round that otherwise finished cleanly are the
            // same cut-off, seen from the other side.
            //
            // Once per turn, a cut-off document call is not the end: when
            // patch_document is on offer the model is told to write the document
            // in parts that each fit, and gets another round to do it. A second
            // cut-off ends the turn with the error.
            let mut rejected_calls: HashMap<String, String> = HashMap::new();
            {
                let cut_off = runnable.iter().find(|call| {
                    tool_call_arguments_cut_off(call)
                        && (outcome.hit_output_limit || tool_call_arguments_end_early(call))
                });
                let recoverable = cut_off.filter(|call| {
                    !output_limit_recovery_used
                        && is_document_content_tool(&call.name)
                        && current_request
                            .tool_definitions
                            .iter()
                            .any(|tool| tool.name == agent_tools::PATCH_DOCUMENT_TOOL)
                });
                let message = if let Some(call) = recoverable {
                    output_limit_recovery_used = true;
                    info!(
                        request_id = %request_id,
                        step,
                        tool = %call.name,
                        "document call cut off at the output limit; asking the model to write it in parts"
                    );
                    rejected_calls.insert(
                        call.tool_call_id.clone(),
                        output_limit_recovery_message(call),
                    );
                    None
                } else if let Some(call) = cut_off {
                    Some(output_limit_cut_off_message(call, outcome.output_limit))
                } else if outcome.hit_output_limit && runnable.is_empty() && !outcome.produced_text
                {
                    // The whole limit went on reasoning. Once per turn, try the
                    // same request again asking for less of it: live, a model
                    // spent 6,000, 9,000 and 16,000 tokens thinking before it
                    // wrote a word, and ended each turn with nothing.
                    if !reasoning_retry_used {
                        reasoning_retry_used = true;
                        info!(
                            request_id = %request_id,
                            step,
                            limit = ?outcome.output_limit,
                            "round spent its output limit on reasoning; retrying with low reasoning effort"
                        );
                        let controls = current_request.generation_controls.get_or_insert(
                            provider_core::schema::GenerationControls {
                                temperature: None,
                                top_p: None,
                                max_tokens: None,
                                stop_sequences: None,
                                tool_choice: None,
                                reasoning_effort: None,
                                parallel_tool_calls: None,
                            },
                        );
                        controls.reasoning_effort =
                            Some(provider_core::schema::ReasoningEffort::Low);
                        next_round_label = Some("Retrying with less thinking");
                        continue;
                    }
                    Some(output_limit_empty_message(outcome.output_limit))
                } else {
                    None
                };
                if let Some(message) = message {
                    warn!(
                        request_id = %request_id,
                        step,
                        limit = ?outcome.output_limit,
                        tool = cut_off.map(|call| call.name.as_str()).unwrap_or(""),
                        "round stopped at the output-token limit; ending the turn"
                    );
                    // None of this round's calls run; without a finish their
                    // cards read as if they had.
                    for call in &runnable {
                        let _ = channel.send(ProviderEvent::ToolExecutionFinished {
                            request_id: request_id.clone(),
                            tool_call_id: call.tool_call_id.clone(),
                            tool_name: call.name.clone(),
                            is_error: true,
                            error: Some(
                                "Not run: the model reached its output limit in this step."
                                    .to_string(),
                            ),
                        });
                    }
                    terminal = Some(ProviderEvent::Error {
                        request_id: request_id.clone(),
                        error: provider_core::schema::ProviderError {
                            provider_code: Some(
                                if cut_off.is_some() {
                                    OUTPUT_LIMIT_CODE
                                } else {
                                    OUTPUT_LIMIT_REASONING_CODE
                                }
                                .to_string(),
                            ),
                            message,
                            retryable: false,
                        },
                    });
                    break;
                }
            }

            outcome.completed_tool_calls = runnable;

            // Live, "make the tiles bigger and add a search box" read a 15 kB
            // page 26 times in overlapping ranges, never edited it, and ended
            // on the step limit. Past a few reads of one document in a turn,
            // the call is answered instead of run: the model already has it.
            for call in &outcome.completed_tool_calls {
                if call.name != agent_tools::READ_DOCUMENT_TOOL {
                    continue;
                }
                let Some(artifact_id) = call.arguments.get("artifact_id").and_then(|v| v.as_str())
                else {
                    continue;
                };
                let reads = document_reads.entry(artifact_id.to_string()).or_insert(0);
                *reads += 1;
                if *reads > REPEAT_READ_LIMIT {
                    rejected_calls
                        .insert(call.tool_call_id.clone(), REPEAT_READ_MESSAGE.to_string());
                }
            }

            if outcome.completed_tool_calls.is_empty() {
                // No tool calls requested; the assistant produced a final answer
                // — unless it is writing a draft and stopped with sections
                // still to write: then the app asks for the next one. A turn
                // that wrote nothing continues only when the app asked for the
                // draft and none of it is written (the model said it wrote a
                // section but never called write_section), and only once; a
                // typed question about the outline is just answered.
                if (sections_written_this_turn > 0 || app_sent_turn)
                    && !cancel.is_cancelled()
                    && !deadline.expired(tokio::time::Instant::now())
                {
                    let wrote = sections_written_this_turn > 0;
                    if let Some(heading) = self
                        .draft_section_to_continue(
                            state,
                            &conversation_id,
                            draft_continuations,
                            wrote,
                        )
                        .await
                    {
                        draft_continuations += 1;
                        step_limit += 1;
                        info!(
                            request_id = %request_id,
                            step,
                            continuation = draft_continuations,
                            "draft turn stopped with sections unwritten; asking for the next"
                        );
                        let ask = if wrote {
                            draft_continuation_message(&heading)
                        } else {
                            draft_start_message(&heading)
                        };
                        push_draft_continuation(&mut current_request, &outcome.round_text, &ask);
                        next_round_label = Some("Writing the next section");
                        continue;
                    }
                }
                break;
            }

            // Emit executing_tools phase before executing tools.
            let total = step_limit as u32;
            let round_num = (step + 1) as u32;
            let _ = channel.send(ProviderEvent::AgentPhase {
                request_id: request_id.clone(),
                label: format!(
                    "Running {} tool{}",
                    outcome.completed_tool_calls.len(),
                    if outcome.completed_tool_calls.len() == 1 {
                        ""
                    } else {
                        "s"
                    }
                ),
                round: round_num,
                total_rounds: total,
                sub_phase: "executing_tools".to_string(),
            });

            let tools_cancel = cancel.child_token();
            let user_wait_ms = std::sync::atomic::AtomicU64::new(0);
            let tools_fut = self.execute_resolved_tool_calls(
                state,
                runtime,
                &outcome.completed_tool_calls,
                &request_id,
                &conversation_id,
                Some(&runtime_channel),
                Some(&channel),
                &mut successful_document_creates,
                &mut web_search_calls,
                &mut web_fetch_calls,
                &rejected_calls,
                &tools_cancel,
                &user_wait_ms,
                options.headless,
                options.step_tools,
                options.handoff,
                options.kit,
                options.queue_rounds,
            );
            let mut steered_during_tools: Option<String> = None;
            let tally = tokio::select! {
                biased;
                text = steer_rx.recv() => {
                    if let Some(text) = text {
                        tools_cancel.cancel();
                        deny_pending();
                        steered_during_tools = Some(text);
                    }
                    ToolRoundTally::default()
                }
                tally = tools_fut => tally,
            };
            // Waiting for the user's approval or answer is not the agent's time.
            deadline.pause(std::time::Duration::from_millis(
                user_wait_ms.load(std::sync::atomic::Ordering::Relaxed),
            ));
            let created_this_round = tally.documents_created;
            sections_written_this_turn += tally.sections_written;

            // Saved document progress buys the turn more time: a build in parts is
            // several rounds, and the limit is for turns that stop getting
            // anywhere, not for ones saving a section a minute.
            if tally.document_writes_succeeded > 0 {
                deadline.record_progress(tokio::time::Instant::now());
                // A draft is still being built while outline sections remain
                // unwritten after a section was saved.
                building_document = outcome
                    .completed_tool_calls
                    .iter()
                    .any(|call| saves_writing(&call.name) && call_has_more_to_write(call))
                    || (tally.sections_written > 0
                        && self
                            .draft_section_to_continue(state, &conversation_id, 0, true)
                            .await
                            .is_some());
            }

            if let Some(text) = steered_during_tools {
                if let Err(e) = Self::apply_steer_message(
                    state,
                    &conversation_id,
                    &request_id,
                    &mut current_request,
                    &text,
                    &channel,
                    round_num,
                    total,
                )
                .await
                {
                    warn!(request_id = %request_id, error = %e, "failed to apply steer after tools");
                }
                continue;
            }

            if cancel.is_cancelled() {
                break;
            }

            // A round that only wrote documents, all successfully, is done: the
            // document is saved and open in the panel. Another round would only
            // have the model confirm it — 5 to 28 seconds in live testing — so
            // end here unless the user turned this off. The renderer keeps the
            // turn in history without a closing message.
            if guardrails.finishes_after_document_write()
                && round_only_wrote_documents(
                    &outcome.completed_tool_calls,
                    tally.document_writes_succeeded,
                )
            {
                info!(
                    request_id = %request_id,
                    step,
                    writes = tally.document_writes_succeeded,
                    "round only wrote documents; ending the turn without a confirmation round"
                );
                let index = match &terminal {
                    Some(ProviderEvent::MessageComplete { index, .. }) => *index,
                    _ => 0,
                };
                terminal = Some(ProviderEvent::MessageComplete {
                    request_id: request_id.clone(),
                    index,
                    finish_reason: "stop".to_string(),
                });
                break;
            }

            // After the first successful create, later rounds must not offer
            // write_* — revisions go through edit_* with the returned id.
            if created_this_round > 0 || successful_document_creates > 0 {
                current_request.tool_definitions =
                    narrow_tools_after_document_create(&current_request.tool_definitions);
            }
            load_found_tools(&mut current_request.tool_definitions, tally.found_tools);

            // Past a web cap, calls are answered with a refusal that tells the
            // model to answer. The tools stay declared: removing them made the
            // next round's search calls "undeclared", which the loop drops — and
            // a round with some text and only dropped calls reads as a final
            // answer. Live, that ended a turn on "Let me grab rental rates…"
            // with no answer and no error. A model that ignores the refusal
            // round after round is stopped here, with an error the user sees.
            let all_refused = tally.web_cap_refusals > 0
                && tally.web_cap_refusals as usize == outcome.completed_tool_calls.len();
            web_cap_only_rounds = if all_refused {
                web_cap_only_rounds + 1
            } else {
                0
            };
            if web_cap_only_rounds >= MAX_WEB_CAP_ONLY_ROUNDS {
                warn!(
                    request_id = %request_id,
                    step,
                    "model kept calling web tools past the per-turn cap; ending the turn"
                );
                let event = ProviderEvent::Error {
                    request_id: request_id.clone(),
                    error: provider_core::schema::ProviderError {
                        provider_code: None,
                        message: web_cap_stalled_message(search_cap),
                        retryable: true,
                    },
                };
                let _ =
                    event_log::append_and_apply(&pool, &conversation_id, &request_id, &event).await;
                terminal = Some(event);
                break;
            }

            // Emit reviewing phase after tool execution, before continuation.
            let _ = channel.send(ProviderEvent::AgentPhase {
                request_id: request_id.clone(),
                label: "Reviewing results".to_string(),
                round: round_num,
                total_rounds: total,
                sub_phase: "reviewing".to_string(),
            });

            info!(
                request_id = %request_id,
                step,
                tool_call_count = outcome.completed_tool_calls.len(),
                "agent turn executed tool calls; building continuation request"
            );

            // Build a continuation request and loop for the next round.
            match self
                .build_continuation_request_for_turn(
                    state,
                    &current_request,
                    &outcome.completed_tool_calls,
                    &request_id,
                    Some(outcome.round_text.as_str()).filter(|s| !s.is_empty()),
                    Some(outcome.round_reasoning.as_str()).filter(|s| !s.is_empty()),
                )
                .await
            {
                Ok(continuation) => {
                    current_request = continuation;
                    if step == step_limit - 1 {
                        ended_with_pending_tools = true;
                    }
                    // Continue to next iteration of the loop
                }
                Err(e) => {
                    warn!(
                        request_id = %request_id,
                        step,
                        error = %e,
                        "failed to build continuation request; ending agent turn"
                    );
                    break;
                }
            }
        }

        if ended_with_pending_tools {
            // Supersedes any withheld completion: the turn did not finish, it ran
            // out of steps, and that is what the reader needs to be told.
            terminal = Some(ProviderEvent::Error {
                request_id: request_id.clone(),
                error: provider_core::schema::ProviderError {
                    provider_code: None,
                    message: format!(
                        "Agent turn exceeded max steps ({max_steps}). Increase it in Settings → Agent."
                    ),
                    retryable: false,
                },
            });
        }

        if let Ok(settings) = state.settings() {
            let provider = provider_override.unwrap_or(&settings.active_provider);
            record_turn_model(&pool, &request_id, provider, &active_model_id).await;
        }

        // Emit cumulative usage across all rounds.
        if let Some(usage) = cumulative_usage {
            let _ = channel.send(ProviderEvent::Usage {
                request_id: request_id.clone(),
                usage: usage.clone(),
            });

            if let Ok(settings) = state.settings() {
                persist_usage(
                    state,
                    &pool,
                    &request_id,
                    &conversation_id,
                    provider_override.unwrap_or(&settings.active_provider),
                    &active_model_id,
                    &usage,
                )
                .await;
            }
        }

        // What the turn changed in the chat's folder, with Undo.
        finish_checkpoint(&pool, &conversation_id, &request_id, &channel).await;

        // Close the turn — last, so every content, tool and usage event has
        // already reached the UI. The UI settles the stream here and ignores
        // anything that follows, which is precisely why nothing may be emitted
        // after this point.
        //
        // A turn can legitimately end with nothing owed: cancellation breaks the
        // loop mid-round, so no completion was ever produced and the cancel path
        // owns the UI state.
        if !terminal_forwarded {
            if let Some(event) = terminal {
                let event = match event {
                    // Re-stamp with the turn's canonical id. Continuation rounds
                    // carry a fresh request_id (see `build_continuation_request`),
                    // and every other turn-level event uses the original.
                    ProviderEvent::MessageComplete {
                        index,
                        finish_reason,
                        ..
                    } => ProviderEvent::MessageComplete {
                        request_id: request_id.clone(),
                        index,
                        finish_reason,
                    },
                    other => other,
                };
                let _ = channel.send(event);
            }
        }

        // Ensure the active entry is cleared (run_provider_round cleans per-round,
        // but guard against early exits). Safe to attempt removal.
        let _ = self.active.lock().map(|mut g| g.remove(&request_id));

        Ok(StreamHandle { request_id })
    }
}

pub(crate) async fn build_connector_tool_catalog(
    state: &AppState,
) -> Result<crate::connector_runtime::catalog::ConnectorToolCatalog, String> {
    crate::connector_runtime::catalog::load_connector_tool_catalog(&state.db).await
}

/// Name the model that wrote the reply on its message, so the reply keeps
/// it after a reload (a retry can run on another model). Best-effort.
async fn record_turn_model(pool: &sqlx::SqlitePool, request_id: &str, provider: &str, model: &str) {
    if let Err(e) = messages::set_turn_model(pool, request_id, provider, model).await {
        warn!(request_id = %request_id, error = %e, "could not record the reply's model");
    }
}

/// Persist one `usage_summary` row for a request, keyed by the assistant
/// message the request produced. Best-effort: analytics must never break a
/// chat turn, so failures are logged and swallowed. Both the agent loop and the
/// tool-less single-round path call this, exactly once per request.
async fn persist_usage(
    state: &AppState,
    pool: &sqlx::SqlitePool,
    request_id: &str,
    conversation_id: &str,
    provider_id: &str,
    model_id: &str,
    usage: &provider_core::schema::ProviderUsage,
) {
    let Ok(Some(message_id)) = messages::get_message_id_by_request(pool, request_id).await else {
        return;
    };
    // Stored for older builds and diagnostics only: the usage tables recompute
    // cost from the token counts when read, so a later price fix (or override)
    // reaches past turns too.
    let cost = state
        .resolve_model_price(provider_id, model_id)
        .map(|resolved| {
            provider_core::pricing::estimate_cost_cents(
                provider_id,
                crate::db::repository::usage_summary::token_counts(usage),
                &resolved.price,
            )
        })
        .filter(|cents| *cents > 0.0)
        .map(|cents| format!("{cents:.4}"));
    if let Err(e) = usage_summary::insert_usage_summary(
        pool,
        usage_summary::UsageSummaryRow {
            message_id: &message_id,
            conversation_id,
            provider_id,
            model_id,
            input_tokens: usage.input_tokens.unwrap_or(0) as i64,
            output_tokens: usage.output_tokens.unwrap_or(0) as i64,
            cache_read_tokens: usage.cache_read_tokens.unwrap_or(0) as i64,
            cache_write_tokens: usage.cache_write_tokens.unwrap_or(0) as i64,
            cost_estimate: cost.as_deref(),
        },
    )
    .await
    {
        warn!(
            request_id = %request_id,
            error = %e,
            "usage analytics persistence failed (non-fatal)"
        );
    }
}

impl Default for StreamManager {
    fn default() -> Self {
        Self::new()
    }
}

/// The folder a turn's workspace tools may use. The chat's own folder wins;
/// otherwise the Settings default applies while workspace tools are enabled
/// and acknowledged — unless the user turned folder access off for this chat,
/// in which case no folder applies at all. Mirrors `resolveActiveWorkspaceRoot`
/// in `chat/agentTools.ts`.
/// Snapshot the chat's folder before `request_id` first writes to it, so
/// the turn's changes can be undone (see [`crate::checkpoints`]).
async fn checkpoint_before_write(conversation_id: &str, request_id: &str, root: &std::path::Path) {
    let Some(store) = crate::checkpoints::store() else {
        return;
    };
    let (conversation, turn, root) = (
        conversation_id.to_string(),
        request_id.to_string(),
        root.to_path_buf(),
    );
    let _ = tokio::task::spawn_blocking(move || store.begin(&conversation, &turn, &root)).await;
}

/// End the turn's snapshot and, when it changed files, save and send
/// [`ProviderEvent::FilesChanged`].
async fn finish_checkpoint(
    pool: &sqlx::SqlitePool,
    conversation_id: &str,
    request_id: &str,
    channel: &EventSink<ProviderEvent>,
) {
    let Some(store) = crate::checkpoints::store() else {
        return;
    };
    let (conversation, turn) = (conversation_id.to_string(), request_id.to_string());
    let Ok(Some(changes)) =
        tokio::task::spawn_blocking(move || store.finish(&conversation, &turn)).await
    else {
        return;
    };
    let event = ProviderEvent::FilesChanged {
        request_id: request_id.to_string(),
        files: changes.files,
        total: changes.total,
        unavailable: changes.unavailable,
    };
    if let Err(e) = event_log::append_and_apply(pool, conversation_id, request_id, &event).await {
        warn!(request_id = %request_id, error = %e, "failed to save a turn's file changes");
    }
    let _ = channel.send(event);
}

pub(crate) fn resolve_workspace_root(
    conversation: Option<&provider_core::schema::Conversation>,
    settings: &provider_core::schema::AppSettings,
) -> Option<String> {
    if conversation.is_some_and(conversations::workspace_disabled) {
        return None;
    }
    let from_conversation = conversation
        .and_then(|c| c.workspace_root.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let from_settings =
        if settings.workspace_tools_enabled && settings.workspace_tools_consent_acknowledged {
            settings
                .workspace_root
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
    from_conversation.or(from_settings)
}

#[cfg(test)]
mod workspace_root_tests {
    use super::resolve_workspace_root;
    use provider_core::schema::{AppSettings, Conversation};

    fn conversation(root: Option<&str>, metadata: Option<serde_json::Value>) -> Conversation {
        Conversation {
            id: "c1".into(),
            title: None,
            created_at: String::new(),
            updated_at: String::new(),
            cloud_id: None,
            metadata,
            workspace_root: root.map(str::to_string),
            generation_controls: None,
            user_instructions: None,
        }
    }

    fn default_on() -> AppSettings {
        AppSettings {
            workspace_tools_enabled: true,
            workspace_tools_consent_acknowledged: true,
            workspace_root: Some("D:\\Downloads".into()),
            ..AppSettings::default()
        }
    }

    #[test]
    fn the_chat_folder_wins_then_the_settings_default() {
        let settings = default_on();
        assert_eq!(
            resolve_workspace_root(Some(&conversation(Some("D:\\proj"), None)), &settings)
                .as_deref(),
            Some("D:\\proj")
        );
        assert_eq!(
            resolve_workspace_root(Some(&conversation(None, None)), &settings).as_deref(),
            Some("D:\\Downloads")
        );
        assert_eq!(
            resolve_workspace_root(
                Some(&conversation(None, None)),
                &AppSettings {
                    workspace_tools_enabled: false,
                    ..default_on()
                }
            ),
            None
        );
    }

    #[test]
    fn a_chat_with_folder_access_off_gets_no_folder_not_even_the_default() {
        let off = conversation(None, Some(serde_json::json!({ "workspaceDisabled": true })));
        assert_eq!(resolve_workspace_root(Some(&off), &default_on()), None);
        // Other chats keep the default.
        let other = conversation(None, Some(serde_json::json!({ "something": 1 })));
        assert_eq!(
            resolve_workspace_root(Some(&other), &default_on()).as_deref(),
            Some("D:\\Downloads")
        );
    }
}

#[cfg(test)]
mod hosted_web_tests {
    use super::is_hosted_web_read;
    use provider_core::schema::{ContentAnnotation, ProviderEvent};

    #[test]
    fn the_providers_own_web_search_counts_as_a_web_read() {
        let sources = ProviderEvent::SearchSources {
            request_id: "r".into(),
            index: 0,
            sources: serde_json::json!([{ "url": "https://example.com" }]),
            tool_call_id: None,
        };
        let citation = ProviderEvent::Citation {
            request_id: "r".into(),
            block_id: "b".into(),
            index: 0,
            annotation: ContentAnnotation::UrlCitation {
                url: "https://example.com".into(),
                title: "Example".into(),
                start_index: 0,
                end_index: 4,
            },
        };
        let searched = |tool_calls| ProviderEvent::SearchCost {
            request_id: "r".into(),
            index: 0,
            tool_calls,
        };
        assert!(is_hosted_web_read(&sources));
        assert!(is_hosted_web_read(&citation));
        assert!(is_hosted_web_read(&searched(1)));
        assert!(!is_hosted_web_read(&searched(0)));
        let text = ProviderEvent::ContentDelta {
            request_id: "r".into(),
            block_id: "b".into(),
            index: 0,
            content: "hi".into(),
        };
        assert!(!is_hosted_web_read(&text));
    }
}

#[cfg(test)]
mod local_only_tests {
    use super::ensure_provider_allowed;
    use provider_core::schema::AppSettings;

    fn settings(local_only: bool) -> AppSettings {
        AppSettings {
            local_only,
            ..AppSettings::default()
        }
    }

    fn adapter(id: &str) -> Box<dyn provider_core::ProviderAdapter> {
        provider_core::get_adapter(id).expect("registered adapter")
    }

    #[test]
    fn local_only_refuses_every_cloud_provider() {
        for id in ["anthropic", "openai", "openrouter", "gemini"] {
            let error = ensure_provider_allowed(&settings(true), adapter(id).as_ref(), id)
                .expect_err("cloud provider refused under local_only");
            assert!(error.contains("local_only"), "{id}: {error}");
        }
    }

    #[test]
    fn local_only_allows_local_providers() {
        for id in ["ollama", "lmstudio", "llamacpp", "vllm", "jan"] {
            ensure_provider_allowed(&settings(true), adapter(id).as_ref(), id)
                .unwrap_or_else(|e| panic!("{id} should be allowed: {e}"));
        }
    }

    #[test]
    fn with_local_only_off_every_provider_is_allowed() {
        for id in ["anthropic", "openrouter", "ollama"] {
            ensure_provider_allowed(&settings(false), adapter(id).as_ref(), id)
                .unwrap_or_else(|e| panic!("{id} should be allowed: {e}"));
        }
    }
}

#[cfg(test)]
mod document_round_tests {
    use super::{round_only_wrote_documents, CompletedToolCall};
    use serde_json::json;

    fn call(name: &str, arguments: serde_json::Value) -> CompletedToolCall {
        CompletedToolCall {
            tool_call_id: "c1".into(),
            tool_id: None,
            name: name.into(),
            arguments,
        }
    }

    #[test]
    fn a_finished_write_ends_the_round() {
        let done = call("write_html_document", json!({ "html": "<p>Done.</p>" }));
        assert!(round_only_wrote_documents(&[done], 1));
    }

    #[test]
    fn a_skeleton_with_placeholders_keeps_the_turn_going() {
        // Seen live: a skeleton with CSS/JS placeholders and no more_to_write.
        let script = call(
            "write_html_document",
            json!({ "html": "<style>/* section: styles */</style><script>/* Section: core */</script>" }),
        );
        let html = call(
            "edit_html_document",
            json!({ "artifact_id": "a", "updated_html": "<main><!-- section: moons --></main>" }),
        );
        let markdown = call(
            "write_markdown_document",
            json!({ "markdown": "# Plan\n\n<!--section:budget-->" }),
        );
        for c in [script, html, markdown] {
            assert!(!round_only_wrote_documents(&[c], 1));
        }
    }

    #[test]
    fn an_edit_keeps_the_turn_going() {
        let patch = call(
            "patch_document",
            json!({ "artifact_id": "a", "edits": [{ "old": "a", "new": "b" }] }),
        );
        let edit = call(
            "edit_html_document",
            json!({ "artifact_id": "a", "updated_html": "<p>Done.</p>" }),
        );
        let create = call("write_html_document", json!({ "html": "<p>Done.</p>" }));
        assert!(!round_only_wrote_documents(std::slice::from_ref(&patch), 1));
        assert!(!round_only_wrote_documents(std::slice::from_ref(&edit), 1));
        // A create alongside an edit is not a create-only round.
        assert!(!round_only_wrote_documents(&[create, edit], 2));
    }

    #[test]
    fn the_flag_still_keeps_the_turn_going() {
        let flagged = call(
            "write_html_document",
            json!({ "html": "<p>Part one.</p>", "more_to_write": true }),
        );
        assert!(!round_only_wrote_documents(&[flagged], 1));
    }
}

#[cfg(test)]
mod draft_continuation_tests {
    use super::{
        draft_continuation_message, draft_start_message, next_draft_section,
        push_draft_continuation, unstarted_draft_section,
    };
    use provider_core::schema::{DraftStage, MessageRole, OutlineSection, ProviderRequest};

    fn outline(headings: &[&str]) -> Vec<OutlineSection> {
        headings
            .iter()
            .map(|h| OutlineSection {
                heading: h.to_string(),
                intent: String::new(),
                target_words: None,
            })
            .collect()
    }

    #[test]
    fn the_next_section_is_the_first_unwritten_one_in_the_draft_stage_only() {
        let sections = outline(&["Intro", "Body", "End"]);
        let md = "## Intro\n\nHello.\n\n## Body\n";
        assert_eq!(
            next_draft_section(DraftStage::Draft, &sections, md, 0).as_deref(),
            Some("Body")
        );
        assert_eq!(
            next_draft_section(DraftStage::Outline, &sections, md, 0),
            None
        );
        let done = "## Intro\n\nA.\n\n## Body\n\nB.\n\n## End\n\nC.";
        assert_eq!(
            next_draft_section(DraftStage::Draft, &sections, done, 0),
            None
        );
    }

    // Bug #14: a reply that said "first section written" without calling
    // write_section ended the turn with an empty draft.
    #[test]
    fn an_unstarted_draft_gets_one_more_round_when_nothing_was_written() {
        let sections = outline(&["Intro", "Body"]);
        assert_eq!(
            unstarted_draft_section(DraftStage::Draft, &sections, "", 0).as_deref(),
            Some("Intro")
        );
        // Headings alone are not writing.
        assert_eq!(
            unstarted_draft_section(DraftStage::Draft, &sections, "## Intro\n\n## Body\n", 0)
                .as_deref(),
            Some("Intro")
        );
        // Only once.
        assert_eq!(
            unstarted_draft_section(DraftStage::Draft, &sections, "", 1),
            None
        );
        // Not once something is written: a question about a started draft
        // is answered, not turned into more drafting.
        assert_eq!(
            unstarted_draft_section(DraftStage::Draft, &sections, "## Intro\n\nHi.\n", 0),
            None
        );
        // Not before the outline is approved, nor without one.
        assert_eq!(
            unstarted_draft_section(DraftStage::Outline, &sections, "", 0),
            None
        );
        assert_eq!(unstarted_draft_section(DraftStage::Draft, &[], "", 0), None);
        assert!(draft_start_message("Intro").contains("write_section"));
    }

    #[test]
    fn continuations_stop_at_outline_length_plus_two() {
        let sections = outline(&["Intro", "Body", "End"]);
        assert!(next_draft_section(DraftStage::Draft, &sections, "", 4).is_some());
        assert_eq!(
            next_draft_section(DraftStage::Draft, &sections, "", 5),
            None
        );
    }

    #[test]
    fn a_continuation_appends_the_reply_and_the_request() {
        let mut request = ProviderRequest {
            request_id: "r1".into(),
            conversation_id: "c1".into(),
            model_id: "m".into(),
            messages: vec![],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![],
            generation_controls: None,
            response_format: None,
            web_search: None,
            continue_message_id: None,
        };
        push_draft_continuation(
            &mut request,
            "Intro is done.",
            &draft_continuation_message("Body"),
        );
        assert_eq!(request.messages.len(), 2);
        assert_eq!(request.messages[0].role, MessageRole::Assistant);
        assert_eq!(request.messages[1].role, MessageRole::User);
        assert_eq!(
            request.messages[1].parts[0].content.as_deref(),
            Some("Next: write the section \"Body\" with write_section.")
        );
        assert_ne!(request.request_id, "r1");
        // No reply text: only the request is added.
        push_draft_continuation(&mut request, "  ", "Next");
        assert_eq!(request.messages.len(), 3);
    }
}

#[cfg(test)]
mod browser_prompt_tests {
    use super::*;
    use crate::browser::chat::{PromptAnswer, PromptKind};
    use std::sync::atomic::AtomicU64;

    fn question() -> ProviderEvent {
        ProviderEvent::BrowserQuestionRequested {
            request_id: "req-1".into(),
            tool_call_id: "call-1".into(),
            question: "Finish the check in the browser window.".into(),
            code: None,
            params: Default::default(),
            decline: crate::browser::tools::SKIP_PAGE.into(),
        }
    }

    async fn shown(manager: &StreamManager) {
        while !manager.browser_prompts.is_waiting("call-1") {
            tokio::task::yield_now().await;
        }
    }

    fn kinds(events: &[ProviderEvent]) -> Vec<&'static str> {
        events
            .iter()
            .map(|e| match e {
                ProviderEvent::BrowserQuestionRequested { .. } => "question",
                ProviderEvent::BrowserApprovalRequested { .. } => "approval",
                ProviderEvent::BrowserPromptResolved { tool_call_id, .. } => {
                    assert_eq!(tool_call_id, "call-1");
                    "resolved"
                }
                _ => "other",
            })
            .collect()
    }

    #[tokio::test]
    async fn an_answer_reaches_the_call_and_the_prompt_is_resolved() {
        let manager = StreamManager::new();
        let (sink, events) = crate::event_sink::collector::<ProviderEvent>();
        let cancel = CancellationToken::new();
        let waited = AtomicU64::new(0);
        let args = serde_json::json!({ "url": "https://example.com/" });
        let ctx = BrowserPromptCtx {
            prompts: &manager.browser_prompts,
            request_id: "req-1",
            tool_call_id: "call-1",
            call: Some(("open_page", &args)),
            channel: Some(&sink),
            cancel: &cancel,
            user_wait_ms: &waited,
        };
        let (got, ()) = tokio::join!(ctx.wait(PromptKind::Question, question()), async {
            shown(&manager).await;
            // A window that reloads finds the call and its question again.
            let kept = manager.browser_prompts.shown_for("req-1").expect("kept");
            assert_eq!(kept.tool_name, "open_page");
            assert_eq!(kept.arguments, args);
            assert_eq!(kept.event, question());
            // The wrong kind of answer doesn't count.
            assert!(!manager.answer_browser_action("call-1", true, None));
            assert!(manager.answer_browser_question("call-1", true));
        });
        assert_eq!(got, PromptAnswer::Question { go_on: true });
        assert_eq!(manager.browser_prompts.shown_for("req-1"), None);
        assert_eq!(kinds(&events.lock().unwrap()), vec!["question", "resolved"]);
        // Answered once: there's nothing left to answer.
        assert!(!manager.answer_browser_question("call-1", true));
    }

    #[tokio::test]
    async fn an_approval_answer_carries_remember() {
        let manager = StreamManager::new();
        let (sink, _events) = crate::event_sink::collector::<ProviderEvent>();
        let cancel = CancellationToken::new();
        let waited = AtomicU64::new(0);
        let ctx = BrowserPromptCtx {
            prompts: &manager.browser_prompts,
            request_id: "req-1",
            tool_call_id: "call-1",
            call: None,
            channel: Some(&sink),
            cancel: &cancel,
            user_wait_ms: &waited,
        };
        let (got, ()) = tokio::join!(ctx.wait(PromptKind::Action, question()), async {
            shown(&manager).await;
            assert!(manager.answer_browser_action("call-1", true, Some("all".into())));
        });
        assert_eq!(
            got,
            PromptAnswer::Action {
                send: true,
                remember: Some("all".into())
            }
        );
    }

    #[tokio::test]
    async fn a_steer_declines_the_waiting_prompt() {
        let manager = StreamManager::new();
        let (_cancel, _steer_rx) = manager
            .register_stream_with_steer("req-1", Some("conv-1"))
            .unwrap();
        let (sink, events) = crate::event_sink::collector::<ProviderEvent>();
        let cancel = CancellationToken::new();
        let waited = AtomicU64::new(0);
        let ctx = BrowserPromptCtx {
            prompts: &manager.browser_prompts,
            request_id: "req-1",
            tool_call_id: "call-1",
            call: None,
            channel: Some(&sink),
            cancel: &cancel,
            user_wait_ms: &waited,
        };
        let (got, ()) = tokio::join!(ctx.wait(PromptKind::Action, question()), async {
            shown(&manager).await;
            manager
                .steer_stream("req-1", "Do something else".into())
                .unwrap();
        });
        assert_eq!(got, PromptAnswer::Declined);
        assert_eq!(kinds(&events.lock().unwrap()), vec!["question", "resolved"]);
        assert!(!manager.answer_browser_action("call-1", true, None));
    }

    #[tokio::test]
    async fn stop_declines_and_a_dropped_call_still_resolves() {
        let manager = StreamManager::new();
        let (sink, events) = crate::event_sink::collector::<ProviderEvent>();
        let cancel = CancellationToken::new();
        let waited = AtomicU64::new(0);
        let ctx = BrowserPromptCtx {
            prompts: &manager.browser_prompts,
            request_id: "req-1",
            tool_call_id: "call-1",
            call: None,
            channel: Some(&sink),
            cancel: &cancel,
            user_wait_ms: &waited,
        };
        let (got, ()) = tokio::join!(ctx.wait(PromptKind::Question, question()), async {
            shown(&manager).await;
            cancel.cancel();
        });
        assert_eq!(got, PromptAnswer::Declined);

        // A call dropped mid-wait (a steer drops the whole tool round).
        let fresh = CancellationToken::new();
        let ctx = BrowserPromptCtx {
            cancel: &fresh,
            ..ctx
        };
        let mut wait = Box::pin(ctx.wait(PromptKind::Question, question()));
        tokio::select! {
            _ = &mut wait => panic!("nobody answered"),
            () = shown(&manager) => {}
        }
        drop(wait);
        assert!(!manager.browser_prompts.is_waiting("call-1"));
        assert_eq!(
            kinds(&events.lock().unwrap()),
            vec!["question", "resolved", "question", "resolved"]
        );
    }

    #[tokio::test]
    async fn nowhere_to_ask_declines_at_once() {
        let manager = StreamManager::new();
        let cancel = CancellationToken::new();
        let waited = AtomicU64::new(0);
        let ctx = BrowserPromptCtx {
            prompts: &manager.browser_prompts,
            request_id: "req-1",
            tool_call_id: "call-1",
            call: None,
            channel: None,
            cancel: &cancel,
            user_wait_ms: &waited,
        };
        assert_eq!(
            ctx.wait(PromptKind::Question, question()).await,
            PromptAnswer::Declined
        );
    }

    #[test]
    fn the_browser_note_is_added_once_and_says_what_it_may_do() {
        let tool = |name: &str| provider_core::schema::ToolDefinition {
            tool_id: name.into(),
            name: name.into(),
            description: String::new(),
            input_schema: serde_json::json!({}),
            kind: None,
            host_config: None,
            permission_level: None,
            display_group: None,
            tenant_scope: None,
        };
        let mut request = ProviderRequest {
            request_id: "r1".into(),
            conversation_id: "c1".into(),
            model_id: "m".into(),
            messages: vec![],
            system_prompt: Some("Base.".into()),
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![tool("current_time")],
            generation_controls: None,
            response_format: None,
            web_search: None,
            continue_message_id: None,
        };
        add_browser_system_note(&mut request);
        assert_eq!(request.system_prompt.as_deref(), Some("Base."));

        request.tool_definitions.push(tool("open_page"));
        add_browser_system_note(&mut request);
        add_browser_system_note(&mut request);
        let system = request.system_prompt.clone().unwrap();
        assert!(system.starts_with("Base.\n\n"));
        assert_eq!(
            system
                .matches(crate::browser::tools::BROWSER_SYSTEM)
                .count(),
            1
        );
        assert!(system.contains(crate::browser::tools::READ_ONLY_SYSTEM));

        request.system_prompt = None;
        request.tool_definitions.push(tool("click"));
        add_browser_system_note(&mut request);
        assert!(request
            .system_prompt
            .unwrap()
            .contains(crate::browser::act::ACT_SYSTEM));
    }
}
