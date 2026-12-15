use crate::adapter::{AdapterContext, ModelInfo, ProviderAdapter, StreamParser};
use crate::adapters::{
    message_reasoning, message_text, missing_key, normalized_or_err, openai_user_content,
    parse_fixture_stream, role_to_string, wrap_sse_stream,
};
use crate::error::fatal;
use crate::image_generation::{decode_generated_image, top_level_keys};
use crate::normalize::NormalizedRequest;
use crate::output_limits::FINISH_REASON_LENGTH;
use crate::schema::{
    ContentAnnotation, EmbeddingRequest, EmbeddingResult, GenerationControls,
    ImageGenerationRequest, ImageGenerationResult, Message, MessagePart, MessagePartKind,
    MessageRole, ProviderError, ProviderEvent, ProviderRequest, SearchContextSize, ToolChoice,
};
use crate::transport::{get_json, post_json, post_sse, SseRequest};
use async_trait::async_trait;
use futures::stream::{Stream, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;

/// Phase 7 / M-WebSearch: merge a provider-agnostic hosted-tool config blob
/// onto an existing `tools[]` entry. Shallow merge — keys in `overlay` win.
/// Used so adapters can serialize a `ToolDefinition.host_config` onto the
/// provider-specific tool object without forking the type system.
fn merge_json(base: Value, overlay: Value) -> Value {
    match (base, overlay) {
        (Value::Object(mut a), Value::Object(b)) => {
            for (k, v) in b {
                a.insert(k, v);
            }
            Value::Object(a)
        }
        (_, b) => b,
    }
}
use std::pin::Pin;
use tokio_util::sync::CancellationToken;

const DEFAULT_BASE: &str = "https://api.openai.com/v1";

#[derive(Clone)]
pub struct OpenAiAdapter {
    pub provider_id: &'static str,
    pub display: &'static str,
    pub default_base: &'static str,
    pub optional_api_key: bool,
    pub is_local_endpoint: bool,
    pub extra_headers: &'static [(&'static str, &'static str)],
    /// When true, always POST to `/chat/completions` (e.g. OpenCode Zen chat models).
    pub force_chat_completions: bool,
    /// When true, always POST to `/responses` with the Responses-API payload shape
    /// (e.g. OpenCode Zen GPT models).
    pub force_responses: bool,
    /// Header that carries the key instead of `Authorization: Bearer`
    /// (Azure OpenAI takes `api-key`). `None` sends a bearer token.
    pub api_key_header: Option<&'static str>,
}

impl OpenAiAdapter {
    pub fn official() -> Self {
        Self {
            provider_id: "openai",
            display: "OpenAI",
            default_base: DEFAULT_BASE,
            optional_api_key: false,
            is_local_endpoint: false,
            extra_headers: &[],
            force_chat_completions: false,
            force_responses: false,
            api_key_header: None,
        }
    }

    pub fn compat(default_base: &'static str) -> Self {
        Self {
            provider_id: "openai_compat",
            display: "OpenAI Compatible",
            default_base,
            optional_api_key: true,
            is_local_endpoint: true,
            extra_headers: &[],
            force_chat_completions: false,
            force_responses: false,
            api_key_header: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn preset(
        provider_id: &'static str,
        display: &'static str,
        default_base: &'static str,
        is_local: bool,
        optional_api_key: bool,
        extra_headers: &'static [(&'static str, &'static str)],
        force_chat_completions: bool,
        force_responses: bool,
    ) -> Self {
        Self {
            provider_id,
            display,
            default_base,
            optional_api_key,
            is_local_endpoint: is_local,
            extra_headers,
            force_chat_completions,
            force_responses,
            api_key_header: None,
        }
    }

    /// Endpoint used when the user has not set a base URL.
    #[cfg(test)]
    pub(crate) fn default_base(&self) -> &'static str {
        self.default_base
    }

    /// Whether requests go out without a key when none is stored.
    #[cfg(test)]
    pub(crate) fn optional_api_key(&self) -> bool {
        self.optional_api_key
    }

    /// `pub(crate)`, not private: `openai_preset.rs`'s OpenRouter preset reuses
    /// this directly for its `/images` call, so OpenRouter's image requests
    /// carry the exact same auth + extra headers (e.g. `HTTP-Referer`,
    /// `X-OpenRouter-Title`) its chat requests already do, rather than a second,
    /// possibly-drifting copy of this logic.
    pub(crate) fn request_headers(
        &self,
        ctx: &AdapterContext,
    ) -> Result<reqwest::header::HeaderMap, ProviderError> {
        let token = if let Some(key) = ctx.api_key.as_deref() {
            key
        } else if self.optional_api_key {
            "noop"
        } else {
            return Err(missing_key());
        };
        match self.api_key_header {
            Some(name) => crate::transport::key_header_with_extras(name, token, self.extra_headers),
            None => crate::transport::bearer_header_with_extras(token, self.extra_headers),
        }
    }
}

struct OpenAiParser {
    blocks: HashMap<u32, String>,
    tool_calls: HashMap<u32, (String, String, String, String)>,
    /// Phase 7 / M-WebSearch: open hosted web-search tool calls keyed by the
    /// provider's `ws_*` id. Each holds (tool_call_id, query_text, status)
    /// so we can emit `ToolCallStart` on `output_item.added` and
    /// `ToolCallComplete` on `output_item.done`.
    search_calls: HashMap<String, (String, String, String)>,
    /// Count of completed hosted web-search tool calls in this response.
    /// Surfaced as `ProviderEvent::SearchCost { tool_calls }` so the
    /// usage summary can show "Web searches: N".
    completed_search_calls: u32,
    /// Responses-API function calls, keyed by the item id (`fc_*`) that the
    /// argument-delta events carry, holding the `call_id` the *rest of the
    /// system* uses. The two ids are different and only the item id appears on
    /// `response.function_call_arguments.delta`, so without this map the
    /// streamed arguments cannot be attributed to the call they belong to.
    /// Also holds the arguments streamed so far, for a response that ends
    /// before the call's `output_item.done` arrives.
    function_calls: HashMap<String, (String, String)>,
    /// Set when the response stopped at its output-token limit.
    finish_reason: Option<&'static str>,
    /// OpenRouter web search: URLs already reported as `SearchSources`, so a
    /// citation repeated across chunks is listed once.
    cited_urls: std::collections::HashSet<String>,
    /// OpenRouter web search: the search call opened when the request went
    /// out, as (tool_call_id, query), until its citations (or the end of the
    /// response) complete it. Without a call the turn has no search row and
    /// no Sources entry: the plugin reports only citations.
    openrouter_search: Option<(String, String)>,
}

impl OpenAiParser {
    fn new() -> Self {
        Self {
            blocks: HashMap::new(),
            tool_calls: HashMap::new(),
            search_calls: HashMap::new(),
            completed_search_calls: 0,
            function_calls: HashMap::new(),
            finish_reason: None,
            cited_urls: std::collections::HashSet::new(),
            openrouter_search: None,
        }
    }

    /// A parser for an OpenRouter search turn: `tool_call_id` names the search
    /// call already announced with `ToolCallStart`.
    fn with_openrouter_search(tool_call_id: String, query: String) -> Self {
        Self {
            openrouter_search: Some((tool_call_id, query)),
            ..Self::new()
        }
    }

    /// Completes the announced OpenRouter search call, once.
    fn complete_openrouter_search(
        &mut self,
        request_id: &str,
        sources: &[Value],
        index: &mut usize,
    ) -> Option<ProviderEvent> {
        let (tool_call_id, query) = self.openrouter_search.take()?;
        self.completed_search_calls = self.completed_search_calls.saturating_add(1);
        let mut arguments = json!({ "query": query, "status": "completed" });
        if !sources.is_empty() {
            arguments["sources"] = Value::Array(sources.to_vec());
        }
        let event = ProviderEvent::ToolCallComplete {
            request_id: request_id.to_string(),
            tool_call_id,
            index: *index,
            arguments,
        };
        *index += 1;
        Some(event)
    }

    /// OpenRouter's web plugin returns citations on chat-completions as
    /// `annotations: [{ type: "url_citation", url_citation: { url, title,
    /// start_index, end_index } }]`, on the streamed delta or the final
    /// message. Each becomes a `Citation` on the choice's text block, and new
    /// URLs are listed once as `SearchSources` for the Sources view.
    fn parse_chat_annotations(
        &mut self,
        request_id: &str,
        choice: &Value,
        choice_index: u32,
        index: &mut usize,
    ) -> Vec<ProviderEvent> {
        let mut events = Vec::new();
        let annotations = choice
            .pointer("/delta/annotations")
            .or_else(|| choice.pointer("/message/annotations"))
            .and_then(|v| v.as_array());
        let Some(annotations) = annotations else {
            return events;
        };
        let block_id = self
            .blocks
            .get(&choice_index)
            .cloned()
            .unwrap_or_else(|| format!("block-{choice_index}"));
        let mut new_sources = Vec::new();
        for ann in annotations {
            if ann.get("type").and_then(|v| v.as_str()) != Some("url_citation") {
                continue;
            }
            // Nested (`url_citation: {...}`) on OpenRouter; flat on some proxies.
            let cite = ann.get("url_citation").unwrap_or(ann);
            let url = cite.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if url.is_empty() {
                continue;
            }
            let title = cite.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let start_index = cite
                .get("start_index")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            let end_index = cite.get("end_index").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            events.push(ProviderEvent::Citation {
                request_id: request_id.to_string(),
                block_id: block_id.clone(),
                index: *index,
                annotation: ContentAnnotation::UrlCitation {
                    url: url.to_string(),
                    title: title.to_string(),
                    start_index,
                    end_index,
                },
            });
            *index += 1;
            if self.cited_urls.insert(url.to_string()) {
                new_sources.push(json!({ "url": url, "title": title }));
            }
        }
        if let Some(done) = self.complete_openrouter_search(request_id, &new_sources, index) {
            events.push(done);
        }
        if !new_sources.is_empty() {
            events.push(ProviderEvent::SearchSources {
                request_id: request_id.to_string(),
                index: *index,
                sources: Value::Array(new_sources),
                tool_call_id: None,
            });
            *index += 1;
        }
        events
    }
}

impl StreamParser for OpenAiParser {
    fn parse_chunk(
        &mut self,
        request_id: &str,
        data: &str,
        index: &mut usize,
    ) -> Vec<ProviderEvent> {
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return vec![];
        };

        let mut events = Vec::new();

        // OpenAI (and compat proxies) can stream errors in-band as
        // `{"error": {...}}` chunks — an invalid model, a content-policy
        // rejection, or a mid-stream proxy failure. Without this branch the
        // parser returned `vec![]`, the error was silently dropped, and
        // `wrap_sse_stream` then emitted a bare `MessageComplete` — producing
        // a blank assistant bubble with no diagnostics. Surface it as a
        // `ProviderEvent::Error` instead, mirroring the Anthropic parser.
        if let Some(err) = value.get("error") {
            let message = err
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("OpenAI stream error")
                .to_string();
            events.push(ProviderEvent::Error {
                request_id: request_id.to_string(),
                error: ProviderError {
                    provider_code: err
                        .get("type")
                        .or_else(|| err.get("code"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    retryable: false,
                    message,
                },
            });
            return events;
        }

        let choices = value.get("choices").and_then(|c| c.as_array());

        if let Some(choices) = choices {
            for choice in choices {
                let choice_index = choice.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let delta = choice.get("delta");
                let annotation_events =
                    self.parse_chat_annotations(request_id, choice, choice_index, index);
                events.extend(annotation_events);

                if let Some(delta) = delta {
                    // Reasoning before content so the UI timeline stays chronological
                    // when a single chunk carries both (e.g. GLM/OpenAI-compat with
                    // `content: ""` + `reasoning`). Skip empty strings so a blank
                    // content field does not open a text segment ahead of thought.
                    if let Some(reasoning) = delta
                        .get("reasoning_content")
                        .or_else(|| delta.get("reasoning"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        let block_id = format!("reasoning-{choice_index}");
                        events.push(ProviderEvent::ReasoningDelta {
                            request_id: request_id.to_string(),
                            block_id,
                            index: *index,
                            content: reasoning.to_string(),
                        });
                        *index += 1;
                    } else if let Some(details) =
                        delta.get("reasoning_details").and_then(|v| v.as_array())
                    {
                        // OpenRouter streams structured reasoning_details; pull
                        // plain text / summary so the Thought chip stays in sync.
                        let mut joined = String::new();
                        for detail in details {
                            let piece = detail
                                .get("text")
                                .or_else(|| detail.get("summary"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            if !piece.is_empty() {
                                joined.push_str(piece);
                            }
                        }
                        if !joined.is_empty() {
                            let block_id = format!("reasoning-{choice_index}");
                            events.push(ProviderEvent::ReasoningDelta {
                                request_id: request_id.to_string(),
                                block_id,
                                index: *index,
                                content: joined,
                            });
                            *index += 1;
                        }
                    }

                    if let Some(content) = delta
                        .get("content")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        let block_id = match self.blocks.entry(choice_index) {
                            std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                            std::collections::hash_map::Entry::Vacant(e) => {
                                let block_id = format!("block-{choice_index}");
                                e.insert(block_id.clone());
                                events.push(ProviderEvent::ContentBlockStart {
                                    request_id: request_id.to_string(),
                                    block_id: block_id.clone(),
                                    index: *index,
                                    block_kind: "text".to_string(),
                                });
                                *index += 1;
                                block_id
                            }
                        };
                        events.push(ProviderEvent::ContentDelta {
                            request_id: request_id.to_string(),
                            block_id,
                            index: *index,
                            content: content.to_string(),
                        });
                        *index += 1;
                    }

                    if let Some(tool_calls) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                        for tool_call in tool_calls {
                            let tc_index =
                                tool_call.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                            let tool_call_id = tool_call
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("tool-call")
                                .to_string();
                            let function = tool_call.get("function");
                            let name = function
                                .and_then(|f| f.get("name"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("tool")
                                .to_string();
                            let args_delta = function
                                .and_then(|f| f.get("arguments"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();

                            if let std::collections::hash_map::Entry::Vacant(e) =
                                self.tool_calls.entry(tc_index)
                            {
                                e.insert((
                                    tool_call_id.clone(),
                                    name.clone(),
                                    name.clone(),
                                    String::new(),
                                ));
                                events.push(ProviderEvent::ToolCallStart {
                                    request_id: request_id.to_string(),
                                    tool_call_id: tool_call_id.clone(),
                                    index: *index,
                                    tool_id: name.clone(),
                                    name,
                                });
                                *index += 1;
                            }

                            if !args_delta.is_empty() {
                                if let Some((id, _, _, args)) = self.tool_calls.get_mut(&tc_index) {
                                    args.push_str(&args_delta);
                                    events.push(ProviderEvent::ToolCallDelta {
                                        request_id: request_id.to_string(),
                                        tool_call_id: id.clone(),
                                        index: *index,
                                        content: args_delta,
                                    });
                                    *index += 1;
                                }
                            }
                        }
                    }
                }

                // Any finish ends the in-flight tool calls, not only
                // `tool_calls`: a `length` stop mid-argument would otherwise
                // drop the call without a trace, and the turn would end as if
                // the model had chosen to say nothing. Its arguments are then
                // incomplete JSON and complete as `{ "raw": … }`.
                let finish = choice
                    .get("finish_reason")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                // OpenRouter normalizes `finish_reason` and passes the upstream
                // model's own value as `native_finish_reason`.
                let native = choice.get("native_finish_reason").and_then(|v| v.as_str());
                if finish == Some("length")
                    || matches!(native, Some("length" | "max_tokens" | "MAX_TOKENS"))
                {
                    self.finish_reason = Some(FINISH_REASON_LENGTH);
                }
                if finish.is_some() {
                    if let Some(done) = self.complete_openrouter_search(request_id, &[], index) {
                        events.push(done);
                    }
                    // In the order the model wrote them: a map drains in hash
                    // order, which ran a turn's add_slide calls (and any other
                    // calls that build on each other) in a random order.
                    let mut completed: Vec<_> = self.tool_calls.drain().collect();
                    completed.sort_by_key(|(position, _)| *position);
                    for (_, (tool_call_id, _, _, args)) in completed {
                        let arguments =
                            serde_json::from_str(&args).unwrap_or_else(|_| json!({ "raw": args }));
                        events.push(ProviderEvent::ToolCallComplete {
                            request_id: request_id.to_string(),
                            tool_call_id,
                            index: *index,
                            arguments,
                        });
                        *index += 1;
                    }
                }
            }
        }

        if let Some(usage) = value.get("usage") {
            events.push(ProviderEvent::Usage {
                request_id: request_id.to_string(),
                usage: crate::schema::ProviderUsage {
                    input_tokens: usage
                        .get("prompt_tokens")
                        .and_then(|v| v.as_u64())
                        .or_else(|| usage.get("input_tokens").and_then(|v| v.as_u64())),
                    output_tokens: usage
                        .get("completion_tokens")
                        .and_then(|v| v.as_u64())
                        .or_else(|| usage.get("output_tokens").and_then(|v| v.as_u64())),
                    cache_tokens: usage
                        .get("prompt_tokens_details")
                        .and_then(|d| d.get("cached_tokens"))
                        .and_then(|v| v.as_u64()),
                    cache_read_tokens: usage
                        .get("prompt_tokens_details")
                        .and_then(|d| d.get("cached_tokens"))
                        .and_then(|v| v.as_u64()),
                    cache_write_tokens: None,
                    cost_hint: usage
                        .pointer("/cost_hint")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                },
            });
            *index += 1;
        }

        // -----------------------------------------------------------------
        // Phase 7 / M-WebSearch: Responses-API dispatch.
        //
        // OpenAI's hosted web_search tool surfaces as a discrete output item
        // rather than a function tool call. Items come wrapped in
        // `response.output_item.added` / `response.output_item.done` events
        // with the item under `.item`, or sometimes as a top-level item with
        // `type == "web_search_call"`. URL citations ride the message item's
        // `content[].annotations` arrays.
        //
        // The two helpers below keep the dispatch table out of `parse_chunk`
        // so the chat-completions path above stays untouched.
        // -----------------------------------------------------------------
        if let Some(events_from_item) = self.parse_openai_response_item(request_id, &value, index) {
            events.extend(events_from_item);
        }
        if let Some(events_from_args) =
            self.parse_openai_response_function_args(request_id, &value, index)
        {
            events.extend(events_from_args);
        }
        // Text deltas must be parsed before annotations so `ContentBlockStart`
        // opens the target block before `Citation` events bind to it.
        if let Some(events_from_text) =
            self.parse_openai_response_output_text(request_id, &value, index)
        {
            events.extend(events_from_text);
        }
        if let Some(events_from_annotations) =
            self.parse_openai_response_annotations(request_id, &value, index)
        {
            events.extend(events_from_annotations);
        }
        // Surface the per-response search-call count once, on the same chunk
        // as `MessageComplete` (or whenever the response payload lands). We
        // emit it only when at least one hosted search call completed, to
        // avoid adding noise to non-search turns.
        // Some Responses-compatible servers end a truncated response with
        // `response.completed` and `status: "incomplete"` instead.
        if value.get("type").and_then(|v| v.as_str()) == Some("response.incomplete")
            || value.pointer("/response/status").and_then(|v| v.as_str()) == Some("incomplete")
        {
            events.extend(self.parse_openai_response_incomplete(request_id, &value, index));
        }
        if value.get("type").and_then(|v| v.as_str()) == Some("response.completed")
            && self.completed_search_calls > 0
        {
            let count = self.completed_search_calls;
            self.completed_search_calls = 0;
            events.push(ProviderEvent::SearchCost {
                request_id: request_id.to_string(),
                index: *index,
                tool_calls: count,
            });
            *index += 1;
        }

        events
    }

    fn finish_reason(&self) -> Option<&str> {
        self.finish_reason
    }
}

impl OpenAiParser {
    /// A Responses-API response that stopped early. At the output-token limit
    /// (`incomplete_details.reason == "max_output_tokens"`) a function call can
    /// be left open with no `output_item.done`; complete it from the arguments
    /// streamed so far, so the call is reported as cut off instead of vanishing.
    fn parse_openai_response_incomplete(
        &mut self,
        request_id: &str,
        value: &Value,
        index: &mut usize,
    ) -> Vec<ProviderEvent> {
        if value
            .pointer("/response/incomplete_details/reason")
            .and_then(|v| v.as_str())
            == Some("max_output_tokens")
        {
            self.finish_reason = Some(FINISH_REASON_LENGTH);
        }
        let mut open: Vec<_> = self.function_calls.drain().collect();
        open.sort();
        open.into_iter()
            .map(|(_, (call_id, raw))| {
                let arguments =
                    serde_json::from_str(&raw).unwrap_or_else(|_| json!({ "raw": raw }));
                let event = ProviderEvent::ToolCallComplete {
                    request_id: request_id.to_string(),
                    tool_call_id: call_id,
                    index: *index,
                    arguments,
                };
                *index += 1;
                event
            })
            .collect()
    }

    /// Handle Responses-API output items. Returns events for hosted
    /// `web_search_call` items; ignores everything else (the chat-completions
    /// branch above handles function tool calls and message deltas).
    fn parse_openai_response_item(
        &mut self,
        request_id: &str,
        value: &Value,
        index: &mut usize,
    ) -> Option<Vec<ProviderEvent>> {
        // Locate the item, whether it is wrapped (`response.output_item.*`)
        // or top-level. We accept either shape so the parser stays robust if
        // the upstream serialization changes.
        let item = value.get("item").filter(|v| v.is_object()).or_else(|| {
            if value.get("type").is_some() {
                Some(value)
            } else {
                None
            }
        })?;
        let item_type = item.get("type").and_then(|v| v.as_str())?;
        if item_type == "function_call" {
            return self.parse_openai_response_function_call(request_id, value, item, index);
        }
        if item_type != "web_search_call" {
            return None;
        }

        let event_type = value.get("type").and_then(|v| v.as_str());
        let item_id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("web_search")
            .to_string();
        let query = item
            .pointer("/action/query")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let status = item
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("completed")
            .to_string();

        let mut events = Vec::new();
        let is_done = event_type
            .map(|t| t == "response.output_item.done" || t == "web_search_call")
            .unwrap_or(false);

        if is_done {
            // Complete path: we may not have seen the matching `added`
            // event (e.g. legacy / non-streaming shapes). Synthesize a Start
            // before Complete so the renderer's ToolCallStart/Delta/Complete
            // envelope is consistent.
            if !self.search_calls.contains_key(&item_id) {
                events.push(ProviderEvent::ToolCallStart {
                    request_id: request_id.to_string(),
                    tool_call_id: item_id.clone(),
                    index: *index,
                    tool_id: "web_search".to_string(),
                    name: "web_search".to_string(),
                });
                *index += 1;
            }
            if !query.is_empty() {
                events.push(ProviderEvent::ToolCallDelta {
                    request_id: request_id.to_string(),
                    tool_call_id: item_id.clone(),
                    index: *index,
                    content: query.clone(),
                });
                *index += 1;
            }
            let sources = item
                .pointer("/action/sources")
                .cloned()
                .unwrap_or(Value::Null);
            let arguments = if sources.is_null() {
                json!({ "query": query, "status": status })
            } else {
                json!({ "query": query, "status": status, "sources": sources })
            };
            events.push(ProviderEvent::ToolCallComplete {
                request_id: request_id.to_string(),
                tool_call_id: item_id.clone(),
                index: *index,
                arguments,
            });
            *index += 1;
            self.search_calls.remove(&item_id);
            self.completed_search_calls = self.completed_search_calls.saturating_add(1);
            // Forward sources as a discrete event so the renderer can show a
            // sources list separately from the search block. Only emit when
            // the provider actually returned sources.
            if !sources.is_null() {
                if let Value::Array(arr) = sources {
                    events.push(ProviderEvent::SearchSources {
                        request_id: request_id.to_string(),
                        index: *index,
                        sources: Value::Array(arr),
                        tool_call_id: None,
                    });
                    *index += 1;
                }
            }
        } else {
            // `response.output_item.added`: track the open call so the
            // eventual `done` event can correlate. Emit ToolCallStart here
            // so the renderer sees the search the moment it begins.
            self.search_calls.insert(
                item_id.clone(),
                (item_id.clone(), query.clone(), status.clone()),
            );
            events.push(ProviderEvent::ToolCallStart {
                request_id: request_id.to_string(),
                tool_call_id: item_id,
                index: *index,
                tool_id: "web_search".to_string(),
                name: "web_search".to_string(),
            });
            *index += 1;
        }

        Some(events)
    }

    /// Handle a Responses-API `function_call` output item.
    ///
    /// This is how *client* tools come back on `/responses` — as an output item
    /// with `call_id` / `name` / `arguments`, not as `choices[].delta.tool_calls`,
    /// which is the only shape the chat-completions branch above understands.
    ///
    /// Nothing parsed these, and the consequence was larger than a missing
    /// feature: enabling web search switches the whole request to `/responses`
    /// (see `build_payload`), and the request still declares every function
    /// tool. So the model was offered `write_html`, called it, and the call was
    /// dropped on the floor — the turn ended having produced no visible text and
    /// no runnable tool call. Turning web search *on* silently disabled every
    /// client-side tool, which is the opposite of what the toggle promises.
    ///
    /// The events emitted here are deliberately identical in shape to the
    /// chat-completions branch, so `StreamManager`'s Start→Complete correlation,
    /// the agent loop's declared-tool partition, and the renderer's tool card
    /// all work unchanged.
    fn parse_openai_response_function_call(
        &mut self,
        request_id: &str,
        value: &Value,
        item: &Value,
        index: &mut usize,
    ) -> Option<Vec<ProviderEvent>> {
        // `call_id` is the id the continuation must echo back; `id` (`fc_*`) is
        // only an addressing handle for the delta events. Falling back to `id`
        // keeps a malformed item from producing an unroutable empty tool id.
        let call_id = item
            .get("call_id")
            .and_then(|v| v.as_str())
            .or_else(|| item.get("id").and_then(|v| v.as_str()))?
            .to_string();
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("tool")
            .to_string();
        let item_id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or(call_id.as_str())
            .to_string();

        let event_type = value.get("type").and_then(|v| v.as_str());
        let is_done = event_type
            .map(|t| t == "response.output_item.done" || t == "function_call")
            .unwrap_or(false);

        let mut events = Vec::new();
        if !self.function_calls.contains_key(&item_id) {
            self.function_calls
                .insert(item_id.clone(), (call_id.clone(), String::new()));
            events.push(ProviderEvent::ToolCallStart {
                request_id: request_id.to_string(),
                tool_call_id: call_id.clone(),
                index: *index,
                tool_id: name.clone(),
                name: name.clone(),
            });
            *index += 1;
        }

        if is_done {
            // `output_item.done` carries the complete argument string, so the
            // accumulated deltas are not needed to build the final object —
            // which also means a stream that never sent deltas still completes.
            let raw = item
                .get("arguments")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let arguments = if raw.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&raw).unwrap_or_else(|_| json!({ "raw": raw }))
            };
            self.function_calls.remove(&item_id);
            events.push(ProviderEvent::ToolCallComplete {
                request_id: request_id.to_string(),
                tool_call_id: call_id,
                index: *index,
                arguments,
            });
            *index += 1;
        }

        Some(events)
    }

    /// Stream argument text for an in-flight Responses-API function call.
    ///
    /// Display only — `output_item.done` carries the full argument string, so
    /// the tool still executes correctly if these never arrive. They are
    /// forwarded so the tool card fills in as the model writes, matching the
    /// chat-completions path.
    fn parse_openai_response_function_args(
        &mut self,
        request_id: &str,
        value: &Value,
        index: &mut usize,
    ) -> Option<Vec<ProviderEvent>> {
        if value.get("type").and_then(|v| v.as_str())? != "response.function_call_arguments.delta" {
            return None;
        }
        let item_id = value.get("item_id").and_then(|v| v.as_str())?;
        // Only a call we opened: an unknown id would emit a delta against a
        // tool call the renderer never saw start.
        let delta = value.get("delta").and_then(|v| v.as_str())?;
        if delta.is_empty() {
            return None;
        }
        let (call_id, args) = self.function_calls.get_mut(item_id)?;
        args.push_str(delta);
        let call_id = call_id.clone();
        let event = ProviderEvent::ToolCallDelta {
            request_id: request_id.to_string(),
            tool_call_id: call_id,
            index: *index,
            content: delta.to_string(),
        };
        *index += 1;
        Some(vec![event])
    }

    /// Open a Responses-API content block keyed by `output_index`. Reuses the
    /// chat-completions `blocks` map; the two paths are mutually exclusive per
    /// request (web-search turns use `/responses`, everything else uses
    /// `/chat/completions`).
    fn ensure_response_content_block(
        &mut self,
        request_id: &str,
        output_index: u32,
        index: &mut usize,
    ) -> (String, Option<ProviderEvent>) {
        match self.blocks.entry(output_index) {
            std::collections::hash_map::Entry::Occupied(e) => (e.get().clone(), None),
            std::collections::hash_map::Entry::Vacant(e) => {
                let block_id = format!("block-{output_index}");
                e.insert(block_id.clone());
                let start = ProviderEvent::ContentBlockStart {
                    request_id: request_id.to_string(),
                    block_id: block_id.clone(),
                    index: *index,
                    block_kind: "text".to_string(),
                };
                *index += 1;
                (block_id, Some(start))
            }
        }
    }

    /// Stream assistant prose from Responses-API `output_text` events. The
    /// chat-completions branch above handles `choices[].delta.content`; this
    /// path handles `response.output_text.delta` / `response.output_text.done`.
    fn parse_openai_response_output_text(
        &mut self,
        request_id: &str,
        value: &Value,
        index: &mut usize,
    ) -> Option<Vec<ProviderEvent>> {
        let event_type = value.get("type").and_then(|v| v.as_str())?;
        let is_delta = match event_type {
            "response.output_text.delta" => true,
            "response.output_text.done" => false,
            _ => return None,
        };

        let content = if is_delta {
            value.get("delta").and_then(|v| v.as_str())?
        } else {
            value.get("text").and_then(|v| v.as_str())?
        };
        if content.is_empty() {
            return None;
        }

        let output_index = value
            .get("output_index")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;

        let (block_id, maybe_start) =
            self.ensure_response_content_block(request_id, output_index, index);

        // `output_text.done` repeats the final text after deltas; skip when the
        // block was already opened by an earlier delta on this output item.
        if !is_delta && maybe_start.is_none() {
            return None;
        }

        let mut events = Vec::new();
        if let Some(start) = maybe_start {
            events.push(start);
        }
        events.push(ProviderEvent::ContentDelta {
            request_id: request_id.to_string(),
            block_id,
            index: *index,
            content: content.to_string(),
        });
        *index += 1;

        Some(events)
    }

    /// Surface `url_citation` annotations from Responses-API message items
    /// and from inline `output_text` payloads. Citations are bound to the
    /// originating `ContentBlock` (`block_id`); the renderer walks them in
    /// `start_index`/`end_index` order to insert inline `[n]` markers.
    fn parse_openai_response_annotations(
        &self,
        request_id: &str,
        value: &Value,
        index: &mut usize,
    ) -> Option<Vec<ProviderEvent>> {
        let mut events = Vec::new();

        // The Responses API emits the message item both in `output_item.done`
        // and in `output_text.done` chunks; the latter carries the most
        // up-to-date `text` and `annotations` for a single content part.
        // We pull annotations from both shapes so the renderer sees them
        // regardless of which shape the chunk uses.
        let mut annotations: Vec<&Value> = Vec::new();
        if let Some(arr) = value.get("annotations").and_then(|v| v.as_array()) {
            annotations.extend(arr.iter());
        }
        if let Some(content) = value.get("content").and_then(|v| v.as_array()) {
            for part in content {
                if let Some(arr) = part.get("annotations").and_then(|v| v.as_array()) {
                    annotations.extend(arr.iter());
                }
            }
        }
        if let Some(item_content) = value.pointer("/item/content").and_then(|v| v.as_array()) {
            for part in item_content {
                if let Some(arr) = part.get("annotations").and_then(|v| v.as_array()) {
                    annotations.extend(arr.iter());
                }
            }
        }

        // Bind citations to the most recently opened content block for this
        // response. The chat-completions path uses `block-{choice_index}`
        // ids; the Responses-API message path uses `block-{output_index}`.
        // We use the chunk's `output_index` (preferred) or `item_id` (fallback)
        // to derive a stable id.
        let block_id = value
            .get("output_index")
            .and_then(|v| v.as_u64())
            .map(|i| format!("block-{i}"))
            .or_else(|| {
                value
                    .get("item_id")
                    .and_then(|v| v.as_str())
                    .map(|s| format!("block-{s}"))
            })
            .or_else(|| {
                value
                    .pointer("/item/id")
                    .and_then(|v| v.as_str())
                    .map(|s| format!("block-{s}"))
            })
            .unwrap_or_else(|| "block-0".to_string());

        for ann in annotations {
            if ann.get("type").and_then(|v| v.as_str()) != Some("url_citation") {
                continue;
            }
            let url = ann.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let title = ann.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let start_index = ann.get("start_index").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let end_index = ann.get("end_index").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if url.is_empty() {
                continue;
            }
            events.push(ProviderEvent::Citation {
                request_id: request_id.to_string(),
                block_id: block_id.clone(),
                index: *index,
                annotation: ContentAnnotation::UrlCitation {
                    url: url.to_string(),
                    title: title.to_string(),
                    start_index,
                    end_index,
                },
            });
            *index += 1;
        }

        if events.is_empty() {
            None
        } else {
            Some(events)
        }
    }
}

fn serialize_function_tool(tool: &crate::schema::ToolDefinition, responses_api: bool) -> Value {
    if responses_api {
        // Responses API: name/description/parameters are top-level on the tool
        // object, not nested under `function` (chat-completions shape).
        json!({
            "type": "function",
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.input_schema,
        })
    } else {
        json!({
            "type": "function",
            "function": {
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.input_schema,
            }
        })
    }
}

/// Rewrite chat-completions messages into Responses-API `input` items.
///
/// Plain `{role, content}` messages pass through — the two shapes agree there,
/// which is why one build step served both endpoints. Tool calls are where they
/// diverge, and the divergence is silent: `/responses` does not recognise an
/// assistant message carrying `tool_calls`, nor a `{"role":"tool"}` message. It
/// wants flat items, and the id it correlates on is `call_id`, not
/// `tool_call_id`.
///
/// Without this, the first round of a web-search turn could call a tool but the
/// *continuation* carrying its result was malformed — so the fix that lets
/// `function_call` items be parsed would have produced a turn that ran the tool
/// and then failed on the next request instead of ending quietly. The two
/// halves only work together.
fn to_responses_input(messages: Vec<Value>) -> Vec<Value> {
    let mut input = Vec::with_capacity(messages.len());
    for message in messages {
        let role = message.get("role").and_then(|v| v.as_str()).unwrap_or("");
        let tool_calls = message
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if role == "tool" {
            input.push(json!({
                "type": "function_call_output",
                "call_id": message.get("tool_call_id").and_then(|v| v.as_str()).unwrap_or(""),
                "output": message.get("content").and_then(|v| v.as_str()).unwrap_or(""),
            }));
            continue;
        }

        if role == "assistant" && !tool_calls.is_empty() {
            // Any text the assistant produced alongside its calls is a separate
            // item and has to keep its place ahead of them.
            if let Some(text) = message.get("content").and_then(|v| v.as_str()) {
                if !text.is_empty() {
                    input.push(json!({ "role": "assistant", "content": text }));
                }
            }
            for call in tool_calls {
                let function = call.get("function");
                input.push(json!({
                    "type": "function_call",
                    "call_id": call.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                    "name": function.and_then(|f| f.get("name")).and_then(|v| v.as_str()).unwrap_or(""),
                    "arguments": function
                        .and_then(|f| f.get("arguments"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("{}"),
                }));
            }
            continue;
        }

        // `content: null` is legal in chat-completions and rejected here.
        if message.get("content").map(Value::is_null).unwrap_or(false) {
            let mut cleaned = message.clone();
            cleaned["content"] = json!("");
            input.push(cleaned);
            continue;
        }

        // Multimodal chat-completions content arrays use `text` / `image_url` /
        // `file`. Responses API wants `input_text` / `input_image` /
        // `input_file` instead, with the file's fields flattened onto the part.
        if let Some(parts) = message.get("content").and_then(|v| v.as_array()) {
            if parts.iter().any(|p| {
                matches!(
                    p.get("type").and_then(|t| t.as_str()),
                    Some("text" | "image_url" | "file")
                )
            }) {
                let converted: Vec<Value> = parts
                    .iter()
                    .filter_map(|p| {
                        let ty = p.get("type").and_then(|t| t.as_str())?;
                        match ty {
                            "text" => Some(json!({
                                "type": "input_text",
                                "text": p.get("text").and_then(|t| t.as_str()).unwrap_or(""),
                            })),
                            "image_url" => {
                                let url = p
                                    .pointer("/image_url/url")
                                    .and_then(|u| u.as_str())
                                    .unwrap_or("");
                                Some(json!({
                                    "type": "input_image",
                                    "image_url": url,
                                }))
                            }
                            "file" => {
                                let field = |name: &str| {
                                    p.pointer(&format!("/file/{name}"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string()
                                };
                                Some(json!({
                                    "type": "input_file",
                                    "filename": field("filename"),
                                    "file_data": field("file_data"),
                                }))
                            }
                            _ => None,
                        }
                    })
                    .collect();
                input.push(json!({
                    "role": role,
                    "content": converted,
                }));
                continue;
            }
        }

        input.push(message);
    }
    input
}

/// Whether a provider needs each earlier assistant message's reasoning sent
/// back in `reasoning_content`.
///
/// DeepSeek's thinking mode is on by default, and when a request carries
/// tools, "the reasoning_content must be fully passed back to the API in all
/// subsequent requests — even for turns where the model did not perform a tool
/// call. If your code does not correctly pass back reasoning_content, the API
/// will return a 400 error" (api-docs.deepseek.com/guides/thinking_mode,
/// checked 2026-10-04). Conduit sends tools on ordinary turns, so without this
/// a DeepSeek chat failed from its second request on. Earlier turns come back
/// from the renderer as their answer text only, so their reasoning is sent as
/// an empty string: the field is present, the original thinking is not.
fn replays_reasoning(provider_id: &str) -> bool {
    provider_id == "deepseek"
}

/// DeepSeek's chat API takes only `system`, `user`, `assistant` and `tool`
/// messages (api-docs.deepseek.com/api/create-chat-completion); a `developer`
/// message is folded into the system message instead.
fn accepts_developer_role(provider_id: &str) -> bool {
    provider_id != "deepseek"
}

fn build_payload(
    normalized: &NormalizedRequest,
    force_responses_api: bool,
    provider_id: &str,
) -> Value {
    let request = &normalized.request;
    let mut messages = Vec::new();
    let replay_reasoning = replays_reasoning(provider_id);

    if accepts_developer_role(provider_id) {
        if let Some(system) = &request.system_prompt {
            messages.push(json!({"role": "system", "content": system}));
        }
        if let Some(developer) = &request.developer_prompt {
            messages.push(json!({"role": "developer", "content": developer}));
        }
    } else {
        // One system message carrying both, in the order the two roles would
        // have arrived.
        let system = [&request.system_prompt, &request.developer_prompt]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n");
        if !system.is_empty() {
            messages.push(json!({"role": "system", "content": system}));
        }
    }

    // DeepSeek: every assistant message carries its reasoning back.
    let with_reasoning = |mut msg: Value, message: &Message| -> Value {
        if replay_reasoning {
            msg["reasoning_content"] = json!(message_reasoning(message));
        }
        msg
    };

    for message in &request.messages {
        match message.role {
            MessageRole::Assistant => {
                // Collect ToolCall-kind parts (R4: typed variant instead of metadata digging)
                let tool_call_parts: Vec<&MessagePart> = message
                    .parts
                    .iter()
                    .filter(|p| p.kind == MessagePartKind::ToolCall)
                    .collect();

                if !tool_call_parts.is_empty() {
                    // Assistant message with tool calls
                    let text_content = message_text(message);
                    let tool_calls: Vec<Value> = tool_call_parts
                        .iter()
                        .map(|p| {
                            let name = p
                                .metadata
                                .as_ref()
                                .and_then(|m| m.get("name").and_then(|v| v.as_str()))
                                .unwrap_or("");
                            json!({
                                "id": p.tool_call_id.as_deref().unwrap_or(""),
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": p.content.as_deref().unwrap_or("{}"),
                                }
                            })
                        })
                        .collect();

                    let mut msg = json!({
                        "role": "assistant",
                        "tool_calls": tool_calls,
                    });
                    if !text_content.is_empty() {
                        msg["content"] = json!(text_content);
                    } else {
                        msg["content"] = Value::Null;
                    }
                    messages.push(with_reasoning(msg, message));
                } else {
                    // Fallback: check metadata-based tool_calls for backward compat
                    let legacy_tc = message
                        .parts
                        .iter()
                        .find_map(|p| p.metadata.as_ref()?.get("tool_calls"))
                        .and_then(|v| v.as_array());
                    if let Some(tc_array) = legacy_tc {
                        let text_content = message_text(message);
                        let tool_calls: Vec<Value> = tc_array
                            .iter()
                            .map(|tc| {
                                json!({
                                    "id": tc.get("tool_call_id").and_then(|v| v.as_str()).unwrap_or(""),
                                    "type": "function",
                                    "function": {
                                        "name": tc.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                                        "arguments": tc.get("arguments")
                                            .map(|a| a.to_string())
                                            .unwrap_or_else(|| "{}".to_string()),
                                    }
                                })
                            })
                            .collect();
                        let mut msg = json!({
                            "role": "assistant",
                            "tool_calls": tool_calls,
                        });
                        if !text_content.is_empty() {
                            msg["content"] = json!(text_content);
                        } else {
                            msg["content"] = Value::Null;
                        }
                        messages.push(with_reasoning(msg, message));
                    } else {
                        // Regular assistant text message
                        messages.push(with_reasoning(
                            json!({
                                "role": "assistant",
                                "content": message_text(message),
                            }),
                            message,
                        ));
                    }
                }
            }
            MessageRole::Tool => {
                // Tool result message — one message per tool_call_id
                for part in &message.parts {
                    if part.kind == MessagePartKind::ToolResult {
                        messages.push(json!({
                            "role": "tool",
                            "tool_call_id": part.tool_call_id.as_deref().unwrap_or(""),
                            "content": part.content.as_deref().unwrap_or(""),
                        }));
                    }
                }
            }
            _ => {
                // System, Developer, User — multimodal when images are present
                messages.push(json!({
                    "role": role_to_string(&message.role),
                    "content": if message.role == MessageRole::User {
                        openai_user_content(message)
                    } else {
                        json!(message_text(message))
                    },
                }));
            }
        }
    }

    let web_search_intent = request
        .web_search
        .as_ref()
        .map(|w| w.enabled)
        .unwrap_or(false);
    // OpenRouter searches through its `web` plugin on chat-completions; every
    // other OpenAI-shaped endpoint uses the Responses API's hosted tool.
    let openrouter_search = web_search_intent && provider_id == "openrouter";
    let responses_api = (web_search_intent && !openrouter_search) || force_responses_api;

    if !responses_api && provider_id == "openrouter" && request.model_id.starts_with("anthropic/") {
        mark_openrouter_anthropic_cache(&mut messages);
    }

    let mut body = json!({
      "model": request.model_id,
      "stream": true,
    });

    // `stream_options.include_usage` is chat-completions only. The Responses API
    // rejects it with `unknown_parameter` and the whole request fails — which
    // blocks web search even when the user opted in.
    if !responses_api {
        body["stream_options"] = json!({ "include_usage": true });
    }

    // Phase 7 / M-WebSearch: the Responses API (`/responses`) takes `input`
    // rather than `messages`. The two payloads are largely compatible — the
    // messages above are `{role, content}` shaped; Responses accepts that
    // shape directly under `input`. Rename the field so a single `messages`
    // build step serves both endpoints.
    if responses_api {
        body["input"] = json!(to_responses_input(messages));
    } else {
        body["messages"] = json!(messages);
    }

    // OpenRouter's `web` plugin replaces hosted tools, and its strict
    // chat-completions schema rejects a `{"type": "web_search"}` tool entry.
    let sent_tools: Vec<&crate::schema::ToolDefinition> = request
        .tool_definitions
        .iter()
        .filter(|tool| {
            !(openrouter_search && matches!(tool.kind, Some(crate::schema::ToolKind::Hosted)))
        })
        .collect();
    if !sent_tools.is_empty() {
        let tools: Vec<Value> = sent_tools
            .into_iter()
            .map(|tool| {
                // Phase 7 / M-WebSearch: hosted tools ride alongside function
                // tools on the same `tools` array, but with a different shape.
                // The renderer / catalog marks them with `kind = Hosted`; the
                // adapter is the sole authority on the wire shape per provider.
                if matches!(tool.kind, Some(crate::schema::ToolKind::Hosted)) {
                    let mut obj = json!({ "type": tool.name });
                    if let Some(cfg) = &tool.host_config {
                        obj = merge_json(obj, cfg.clone());
                    }
                    obj
                } else {
                    serialize_function_tool(tool, responses_api)
                }
            })
            .collect();
        body["tools"] = json!(tools);
    }

    // Phase 7 / M-WebSearch: inject the hosted `web_search` tool when the
    // turn opts in. The provider-agnostic `WebSearchRequest` is serialized
    // directly onto the Responses-API tool object. Domain lists are forwarded
    // as-is; the provider validates entries and rejects malformed ones in-band
    // (the existing `{"error":...}` branch surfaces them as `ProviderEvent::Error`).
    if let Some(ws) = request
        .web_search
        .as_ref()
        .filter(|w| w.enabled && openrouter_search)
    {
        body["plugins"] = json!([openrouter_web_plugin(ws)]);
        if let Some(size) = ws.search_context_size {
            body["web_search_options"] = json!({ "search_context_size": context_size_name(size) });
        }
    }

    if let Some(ws) = request
        .web_search
        .as_ref()
        .filter(|w| w.enabled && !openrouter_search)
    {
        let mut web_search_tool = json!({ "type": "web_search" });
        if let Some(size) = ws.search_context_size {
            web_search_tool["search_context_size"] = json!(context_size_name(size));
        }
        if let Some(filters) = &ws.filters {
            let mut f = serde_json::Map::new();
            if let Some(allowed) = &filters.allowed_domains {
                if !allowed.is_empty() {
                    f.insert("allowed_domains".to_string(), json!(allowed));
                }
            }
            if let Some(blocked) = &filters.blocked_domains {
                if !blocked.is_empty() {
                    f.insert("blocked_domains".to_string(), json!(blocked));
                }
            }
            if !f.is_empty() {
                web_search_tool["filters"] = Value::Object(f);
            }
        }
        if let Some(external) = ws.external_web_access {
            web_search_tool["external_web_access"] = json!(external);
        }
        if let Some(budget) = ws.return_token_budget {
            let value = match budget {
                crate::schema::ReturnTokenBudget::Default => "default",
                crate::schema::ReturnTokenBudget::Unlimited => "unlimited",
            };
            web_search_tool["return_token_budget"] = json!(value);
        }
        if let Some(loc) = &ws.user_location {
            web_search_tool["user_location"] = json!({
                "type": "approximate",
                "approximate": {
                    "country": loc.country,
                    "city": loc.city,
                    "region": loc.region,
                }
            });
        }

        // Append to the `tools` array we built above. `build_payload` always
        // initializes `tools` as an array when the request carried any tool
        // definitions, so we can safely extend in place.
        if let Some(arr) = body.get_mut("tools").and_then(|v| v.as_array_mut()) {
            arr.push(web_search_tool);
        } else {
            body["tools"] = json!([web_search_tool]);
        }

        if ws.include_sources.unwrap_or(false) {
            let include_entry = json!("web_search_call.action.sources");
            if let Some(arr) = body.get_mut("include").and_then(|v| v.as_array_mut()) {
                if !arr.iter().any(|v| v == &include_entry) {
                    arr.push(include_entry);
                }
            } else {
                body["include"] = json!([include_entry]);
            }
        }
    }

    if let Some(controls) = &request.generation_controls {
        apply_controls(
            &mut body,
            controls,
            responses_api,
            provider_id,
            &request.model_id,
        );
    }

    body
}

/// Whether a model behind an OpenAI-style endpoint accepts a reasoning effort
/// of `low`, `medium` and `high`. OpenAI returns an error for the field on
/// models without reasoning (`gpt-4o`, `gpt-5-chat-latest`), on `o1-mini` and
/// `o1-preview`, and for anything but `high` on the `-pro` models; other
/// vendors' endpoints either reject unknown fields or ignore them. So the
/// field goes only to OpenAI's reasoning families — o1/o3/o4, GPT-5 and later,
/// `codex-mini` — and the open-weight `gpt-oss` models, whichever endpoint
/// serves them (Groq, Together, LM Studio and vLLM take it for those).
/// OpenRouter is decided separately: it drops the field for models without
/// reasoning.
pub fn openai_model_takes_reasoning_effort(model_id: &str) -> bool {
    let model = model_id.trim().to_ascii_lowercase();
    // Gateway ids carry a vendor prefix (`openai/gpt-5`).
    let model = model.rsplit('/').next().unwrap_or(&model);
    if model.contains("-chat") || model.contains("search") || model.contains("deep-research") {
        return false;
    }
    if model.starts_with("gpt-oss") || model.starts_with("codex-mini") {
        return true;
    }
    if let Some(rest) = model.strip_prefix("gpt-") {
        let major = rest
            .split(['-', '.'])
            .next()
            .and_then(|m| m.parse::<u32>().ok());
        // `gpt-5-pro` accepts only `high`.
        return major.is_some_and(|m| m >= 5) && !rest.contains("-pro");
    }
    if let Some(rest) = model.strip_prefix('o') {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        return match digits.parse::<u32>() {
            Ok(1) => !(rest.starts_with("1-mini") || rest.starts_with("1-preview")),
            Ok(n) => n >= 3,
            Err(_) => false,
        };
    }
    false
}

/// Prompt caching for Claude models on OpenRouter. Anthropic only caches at
/// explicit `cache_control` breakpoints, and OpenRouter passes them through on
/// chat-completions text parts (openrouter.ai/docs prompt caching guide); other
/// upstreams cache automatically and never see this. Marks, at most three of
/// Anthropic's four: the system message, the last user message (so the next
/// request reads the history back), and the user message before it (where the
/// previous request put its own mark).
fn mark_openrouter_anthropic_cache(messages: &mut [Value]) {
    let role_is = |m: &Value, role: &str| m.get("role").and_then(Value::as_str) == Some(role);
    if let Some(system) = messages.iter_mut().find(|m| role_is(m, "system")) {
        mark_openrouter_text(system);
    }
    let users: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| role_is(m, "user"))
        .map(|(i, _)| i)
        .collect();
    for &index in users.iter().rev().take(2) {
        mark_openrouter_text(&mut messages[index]);
    }
}

/// Put `cache_control` on a message's last non-empty text part, turning plain
/// string content into the one-part array form.
fn mark_openrouter_text(message: &mut Value) {
    let cache_control = json!({ "type": "ephemeral" });
    match message.get_mut("content") {
        Some(Value::String(text)) if !text.is_empty() => {
            let text = std::mem::take(text);
            message["content"] =
                json!([{ "type": "text", "text": text, "cache_control": cache_control }]);
        }
        Some(Value::Array(parts)) => {
            if let Some(part) = parts.iter_mut().rev().find(|p| {
                p.get("type").and_then(Value::as_str) == Some("text")
                    && p.get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|t| !t.is_empty())
            }) {
                part["cache_control"] = cache_control;
            }
        }
        _ => {}
    }
}

fn apply_controls(
    body: &mut Value,
    controls: &GenerationControls,
    responses_api: bool,
    provider_id: &str,
    model_id: &str,
) {
    let effort = controls
        .reasoning_effort
        .filter(|_| provider_id == "openrouter" || openai_model_takes_reasoning_effort(model_id));
    if let Some(effort) = effort {
        // The Responses API and OpenRouter take a `reasoning` object;
        // chat-completions endpoints use the flat `reasoning_effort`.
        if responses_api || provider_id == "openrouter" {
            body["reasoning"] = json!({ "effort": effort.as_str() });
        } else {
            body["reasoning_effort"] = json!(effort.as_str());
        }
    }
    if let Some(temp) = controls.temperature {
        body["temperature"] = json!(temp);
    }
    if let Some(top_p) = controls.top_p {
        body["top_p"] = json!(top_p);
    }
    if let Some(max_tokens) = controls.max_tokens {
        // `/responses` names the limit `max_output_tokens`; `max_tokens` is a
        // chat-completions field.
        let field = if responses_api {
            "max_output_tokens"
        } else {
            "max_tokens"
        };
        body[field] = json!(max_tokens);
    }
    if let Some(stops) = &controls.stop_sequences {
        body["stop"] = json!(stops);
    }
    if let Some(choice) = &controls.tool_choice {
        body["tool_choice"] = match choice {
            ToolChoice::Auto => json!("auto"),
            ToolChoice::None => json!("none"),
            ToolChoice::Required => json!("required"),
            ToolChoice::Specific { tool_id } => {
                json!({"type": "function", "function": {"name": tool_id}})
            }
        };
    }
    // Chat completions (OpenRouter included) and `/responses` both take a
    // top-level `parallel_tool_calls`; some endpoints reject it without tools.
    if controls.parallel_tool_calls == Some(false) && body.get("tools").is_some() {
        body["parallel_tool_calls"] = json!(false);
    }
}

/// `pub(crate)` for the same reason as `request_headers` above — reused by
/// `openai_preset.rs`'s OpenRouter image-generation call.
pub(crate) fn base_url(adapter: &OpenAiAdapter, ctx: &AdapterContext) -> String {
    let base = ctx
        .base_url
        .clone()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| adapter.default_base.to_string());
    base.trim_end_matches('/').to_string()
}

/// True for a `/models` entry whose `type` names a non-chat model. Gateways
/// such as Vercel AI Gateway list embedding, image, speech and video models
/// next to chat ones; they would only fail in the composer. Entries without a
/// `type`, or with one we do not know, stay listed.
fn listed_as_non_chat(item: &Value) -> bool {
    matches!(
        item.get("type").and_then(Value::as_str),
        Some(
            "embedding"
                | "embeddings"
                | "image"
                | "video"
                | "speech"
                | "transcription"
                | "reranking"
                | "rerank"
                | "realtime"
                | "moderation"
                | "audio"
        )
    )
}

/// AI/ML API's `/models` lists everything it serves, each row typed by the
/// endpoint that runs it (`openai/chat-completions`, `anthropic/messages`,
/// `openai/image-generations`, video jobs, ...). This adapter speaks
/// chat-completions, so other rows would fail in the composer (and an
/// Anthropic-shaped row repeats a chat model). Rows with no `type` stay.
fn listed_for_another_endpoint(provider_id: &str, item: &Value) -> bool {
    provider_id == "aimlapi"
        && item
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t != "openai/chat-completions")
}

#[async_trait]
impl ProviderAdapter for OpenAiAdapter {
    fn id(&self) -> &'static str {
        self.provider_id
    }

    fn display_name(&self) -> &'static str {
        self.display
    }

    fn is_local(&self) -> bool {
        self.is_local_endpoint
    }

    async fn validate_credentials(&self, ctx: &AdapterContext) -> Result<(), ProviderError> {
        let cancel = CancellationToken::new();
        let _ = get_json(
            &ctx.http,
            &format!("{}/models", base_url(self, ctx)),
            self.request_headers(ctx)?,
            cancel,
        )
        .await?;
        Ok(())
    }

    async fn list_models(&self, ctx: &AdapterContext) -> Result<Vec<ModelInfo>, ProviderError> {
        let cancel = CancellationToken::new();
        let headers = self.request_headers(ctx)?;

        let response = get_json(
            &ctx.http,
            &format!("{}/models", base_url(self, ctx)),
            headers,
            cancel,
        )
        .await?;

        let models = response
            .pointer("/data")
            .and_then(|d| d.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter(|item| !listed_as_non_chat(item))
                    .filter(|item| !listed_for_another_endpoint(self.provider_id, item))
                    .filter_map(|item| {
                        let id = item.get("id")?.as_str()?.to_string();
                        Some(ModelInfo {
                            id,
                            // AI/ML API keeps the name under `info`.
                            display_name: item
                                .get("name")
                                .or_else(|| item.pointer("/info/name"))
                                .and_then(|v| v.as_str())
                                .map(str::to_string),
                            price: crate::pricing::parse_listed_price(item),
                            accepts_file_input: crate::vision::listed_file_input(item),
                            accepts_image_input: crate::vision::listed_image_input(item),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(models)
    }

    /// t0-8 M2: `POST {base}/images/generations`. OpenAI returns base64 by
    /// default (no `response_format` is sent, so the provider's own default
    /// applies) — see `parse_image_response` for the URL-response fallback.
    async fn generate_image(
        &self,
        request: ImageGenerationRequest,
        ctx: &AdapterContext,
    ) -> Result<ImageGenerationResult, ProviderError> {
        let headers = self.request_headers(ctx)?;
        let mut body = json!({
            "model": request.model_id,
            "prompt": request.prompt,
            "n": 1,
        });
        if let Some(size) = request.size.as_deref().filter(|s| !s.trim().is_empty()) {
            body["size"] = json!(size);
        }

        let cancel = CancellationToken::new();
        let response = post_json(
            &ctx.http,
            &format!("{}/images/generations", base_url(self, ctx)),
            headers,
            body,
            cancel,
        )
        .await?;

        parse_image_response(&response)
    }

    /// t1-6 M1: `POST {base}/embeddings`. `input` accepts either a string or
    /// an array of strings — always sends an array here, one entry per
    /// input, since that's the shape a batch call needs. The response's
    /// `data[]` entries are **not guaranteed to come back in order** (verified
    /// against live docs), so decoding goes through
    /// `embeddings::parse_openai_style_embeddings_response`, which sorts by
    /// `index` before handing the vectors to `validate_vectors`.
    async fn generate_embeddings(
        &self,
        request: EmbeddingRequest,
        ctx: &AdapterContext,
    ) -> Result<EmbeddingResult, ProviderError> {
        let headers = self.request_headers(ctx)?;
        let body = json!({
            "model": request.model_id,
            "input": request.inputs,
            "encoding_format": "float",
        });

        let cancel = CancellationToken::new();
        let response = post_json(
            &ctx.http,
            &format!("{}/embeddings", base_url(self, ctx)),
            headers,
            body,
            cancel,
        )
        .await?;

        let expected = request.inputs.len();
        crate::embeddings::parse_openai_style_embeddings_response(
            "openai",
            &response,
            expected,
            request.model_id,
        )
    }

    /// `POST {base}/audio/transcriptions` as multipart: `file`, `model` and an
    /// optional `language`. The presets that support it (OpenRouter, Groq)
    /// delegate here, so they send their own headers and base URL.
    async fn transcribe_audio(
        &self,
        request: crate::transcription::TranscriptionRequest,
        ctx: &AdapterContext,
    ) -> Result<String, ProviderError> {
        let headers = self.request_headers(ctx)?;
        let mut fields = vec![("model", request.model_id.clone())];
        if let Some(language) = request.language.filter(|l| !l.trim().is_empty()) {
            fields.push(("language", language));
        }
        let file = crate::transport::MultipartFile {
            field: "file",
            file_name: format!("dictation.{}", request.format),
            mime: crate::transcription::audio_mime(request.format),
            bytes: request.audio,
        };
        let response = crate::transport::post_multipart(
            &ctx.http,
            &format!("{}/audio/transcriptions", base_url(self, ctx)),
            headers,
            fields,
            file,
            CancellationToken::new(),
        )
        .await?;
        crate::transcription::parse_transcription_response(self.provider_id, &response)
    }

    async fn stream_chat(
        &self,
        mut request: ProviderRequest,
        ctx: AdapterContext,
        cancel: CancellationToken,
    ) -> Result<Pin<Box<dyn Stream<Item = ProviderEvent> + Send>>, ProviderError> {
        // Phase 7 / M-WebSearch: trust-boundary check. Refuse to send any
        // hosted search tool when `local_only` is on. The renderer's chat-bar
        // hides the toggle, and `stream_manager.rs` blocks cloud providers
        // outright when local-only is on; this is defense-in-depth so a
        // direct adapter call (e.g. from a future tenant-provided MCP server)
        // cannot bypass the user's local-only intent.
        let web_search_intent = request
            .web_search
            .as_ref()
            .map(|w| w.enabled)
            .unwrap_or(false);
        if ctx.local_only && web_search_intent {
            return Err(ProviderError {
                provider_code: Some("local_only_block".to_string()),
                retryable: false,
                message: "Web search is disabled while local-only mode is on.".to_string(),
            });
        }

        let resolved_base = base_url(self, &ctx);
        let mut search_unavailable: Option<ProviderEvent> = None;
        if web_search_intent
            && !endpoint_supports_hosted_search(Some(&resolved_base))
            && !openrouter_hosts_search(self.provider_id, Some(&resolved_base))
        {
            let endpoint_msg = resolved_base.clone();
            search_unavailable = Some(ProviderEvent::SearchUnavailable {
                request_id: request.request_id.clone(),
                index: 0,
                code: "endpoint_mismatch".to_string(),
                message: format!(
                    "The configured OpenAI-compatible endpoint ({endpoint_msg}) does not host web search. Falling back to a no-search response."
                ),
            });
            request.web_search = None;
            request.tool_definitions = std::mem::take(&mut request.tool_definitions)
                .into_iter()
                .filter(|t| !matches!(t.kind, Some(crate::schema::ToolKind::Hosted)))
                .collect();
        }

        let normalized = normalized_or_err(request)?;
        let request_id = normalized.request.request_id.clone();
        let body = build_payload(&normalized, self.force_responses, self.provider_id);

        let headers = self.request_headers(&ctx)?;

        // Phase 7 / M-WebSearch: hosted web_search lives on the Responses API.
        // Switch to `/responses` when the turn opted in. The chat-completions
        // path is preserved for turns that did not opt in (and for non-search
        // function tools, which still work on both endpoints).
        let searching = web_search_intent && search_unavailable.is_none();
        let openrouter_search =
            searching && openrouter_hosts_search(self.provider_id, Some(&resolved_base));
        let endpoint = chat_endpoint(
            self.force_chat_completions,
            self.force_responses,
            searching,
            openrouter_search,
        );
        // OpenRouter does not report its search query; the row shows what the
        // user asked instead.
        let openrouter_search_call = openrouter_search.then(|| {
            (
                format!("openrouter-web-{request_id}"),
                last_user_text(&normalized.request, 120),
            )
        });

        let sse = post_sse(
            &ctx.http,
            SseRequest {
                url: format!("{}/{}", base_url(self, &ctx), endpoint),
                headers,
                body,
            },
            cancel,
        )
        .await?;

        if let Some((tool_call_id, query)) = openrouter_search_call {
            let start = ProviderEvent::ToolCallStart {
                request_id: request_id.clone(),
                tool_call_id: tool_call_id.clone(),
                index: 0,
                tool_id: "web_search".to_string(),
                name: "web_search".to_string(),
            };
            let parser = OpenAiParser::with_openrouter_search(tool_call_id, query);
            let inner = wrap_sse_stream(request_id, parser, sse);
            let prefix = async_stream::stream! {
                yield start;
            };
            return Ok(Box::pin(prefix.chain(inner)));
        }
        let inner = wrap_sse_stream(request_id, OpenAiParser::new(), sse);
        if let Some(unavailable) = search_unavailable {
            let prefix = async_stream::stream! {
                yield unavailable;
            };
            Ok(Box::pin(prefix.chain(inner)))
        } else {
            Ok(inner)
        }
    }
}

/// The latest user message's text, cut to `max` characters, for a search row.
fn last_user_text(request: &ProviderRequest, max: usize) -> String {
    request
        .messages
        .iter()
        .rev()
        .find(|m| matches!(m.role, crate::schema::MessageRole::User))
        .map(|m| {
            m.parts
                .iter()
                .filter_map(|p| p.content.as_deref())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|text| text.chars().take(max).collect())
        .unwrap_or_default()
}

/// Which endpoint a request goes to. Hosted search lives on the Responses API,
/// except OpenRouter's `web` plugin, which rides on chat-completions (live,
/// 2026-10-02: the chat-completions body sent to `/responses` failed
/// OpenRouter's tool validation).
fn chat_endpoint(
    force_chat_completions: bool,
    force_responses: bool,
    searching: bool,
    openrouter_search: bool,
) -> &'static str {
    if force_chat_completions || openrouter_search {
        "chat/completions"
    } else if force_responses || searching {
        "responses"
    } else {
        "chat/completions"
    }
}

fn context_size_name(size: SearchContextSize) -> &'static str {
    match size {
        SearchContextSize::Low => "low",
        SearchContextSize::Medium => "medium",
        SearchContextSize::High => "high",
    }
}

/// OpenRouter's `web` plugin: the provider's own search for OpenAI,
/// Anthropic and Google models, Exa for the rest, billed to the same key.
/// Domain filters map to `include_domains` / `exclude_domains`.
fn openrouter_web_plugin(ws: &crate::schema::WebSearchRequest) -> Value {
    let mut plugin = json!({ "id": "web" });
    if let Some(filters) = &ws.filters {
        if let Some(allowed) = filters.allowed_domains.as_ref().filter(|d| !d.is_empty()) {
            plugin["include_domains"] = json!(allowed);
        }
        if let Some(blocked) = filters.blocked_domains.as_ref().filter(|d| !d.is_empty()) {
            plugin["exclude_domains"] = json!(blocked);
        }
    }
    plugin
}

/// OpenRouter hosts search through its `web` plugin, but only for the
/// OpenRouter provider on OpenRouter's own host: a generic OpenAI-compatible
/// endpoint pointed there would send the Responses-API tool instead.
pub(crate) fn openrouter_hosts_search(provider_id: &str, base_url: Option<&str>) -> bool {
    provider_id == "openrouter"
        && base_url
            .and_then(|raw| url::Url::parse(raw).ok())
            .and_then(|u| u.host_str().map(str::to_string))
            .is_some_and(|host| host == "openrouter.ai")
}

/// Phase 7 / M-WebSearch: hosts we trust to implement OpenAI's hosted
/// `web_search` tool on an OpenAI-compatible base URL.
pub(crate) fn endpoint_supports_hosted_search(base_url: Option<&str>) -> bool {
    // M4: extend when Zen v2 routes real upstream search, or move to a
    // descriptor-driven `supports_hosted_search` flag on ProviderDescriptor.
    const OPENAI_HOSTED_SEARCH_HOSTS: &[&str] = &["api.openai.com"];
    let Some(raw) = base_url else {
        return false;
    };
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    OPENAI_HOSTED_SEARCH_HOSTS.contains(&host)
}

pub fn parse_fixture(request_id: &str, fixture: &str) -> Vec<ProviderEvent> {
    parse_fixture_stream(&mut OpenAiParser::new(), request_id, fixture, |line| {
        line.strip_prefix("data:")
            .map(str::trim)
            .filter(|data| *data != "[DONE]")
    })
}

/// t0-8 M2: decode `{"data":[{"b64_json": "...", "revised_prompt": "..."}]}`
/// into raw, MIME-sniffed bytes. If a caller-less-common `url` field shows up
/// instead (the API supports `response_format: "url"`, which this adapter
/// never requests), that is treated as an unsupported response rather than
/// fetched — see the M2 report for why fetch-and-discard was not added here.
pub(crate) fn parse_image_response(value: &Value) -> Result<ImageGenerationResult, ProviderError> {
    let entry = value.pointer("/data/0").ok_or_else(|| {
        fatal(format!(
            "openai image-generation response had no data[0] entry (top-level keys: {})",
            top_level_keys(value)
        ))
    })?;

    if let Some(b64) = entry.get("b64_json").and_then(|v| v.as_str()) {
        return decode_generated_image("openai", b64, Some("image/png"));
    }

    if entry.get("url").and_then(|v| v.as_str()).is_some() {
        return Err(fatal(
            "openai returned an image URL instead of base64 data; URL responses are not \
             supported by this adapter (it never sends response_format=url), so this \
             indicates an unexpected API change",
        ));
    }

    Err(fatal(format!(
        "openai image-generation response data[0] had neither b64_json nor url (keys: {})",
        top_level_keys(entry)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{
        Message, MessagePart, MessagePartKind, MessageRole, PermissionLevel, ToolDefinition,
        ToolKind, WebSearchRequest,
    };

    #[test]
    fn parses_plain_text_fixture() {
        let fixture = include_str!("../../tests/fixtures/openai/plain_text.sse");
        let events = parse_fixture("req-1", fixture);
        assert!(events
            .iter()
            .any(|e| matches!(e, ProviderEvent::ContentDelta { .. })));
    }

    #[test]
    fn surfaces_in_stream_error_chunk() {
        // An in-band `{"error": {...}}` chunk (invalid model, content-policy
        // rejection, proxy failure) must surface as a `ProviderEvent::Error`,
        // not be silently dropped — the bug that produced a blank bubble with
        // no diagnostics for OpenAI-family providers.
        let fixture =
            "data: {\"error\":{\"message\":\"bad model id\",\"type\":\"invalid_request_error\"}}\n";
        let events = parse_fixture("req-1", fixture);
        assert!(events.iter().any(|e| matches!(
            e,
            ProviderEvent::Error { error, .. } if error.message == "bad model id"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            ProviderEvent::Error { error, .. } if error.provider_code.as_deref() == Some("invalid_request_error")
        )));
    }

    #[test]
    fn glm_style_empty_content_plus_reasoning_emits_reasoning_first() {
        // Compat APIs (e.g. GLM via OpenRouter) often send `content: ""` alongside
        // reasoning in the same delta. Empty content must not open a text block
        // ahead of thought.
        let fixture = concat!(
            r#"data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"","reasoning_content":"Let me think."}}]}"#,
            "\n\n",
            r#"data: {"choices":[{"index":0,"delta":{"content":"Rome grew."}}]}"#,
            "\n\n",
        );
        let events = parse_fixture("req-glm", fixture);

        let kinds: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ReasoningDelta { content, .. } if content == "Let me think." => {
                    Some("reasoning")
                }
                ProviderEvent::ContentBlockStart { .. } => Some("content_start"),
                ProviderEvent::ContentDelta { content, .. } if content == "Rome grew." => {
                    Some("content")
                }
                _ => None,
            })
            .collect();

        assert_eq!(
            kinds,
            vec!["reasoning", "content_start", "content"],
            "expected reasoning before any text events, got {kinds:?}"
        );
        assert!(
            !events.iter().any(|e| matches!(
                e,
                ProviderEvent::ContentDelta { content, .. } if content.is_empty()
            )),
            "empty content deltas must be skipped"
        );
    }

    // ---------------------------------------------------------------------
    // Phase 7 / M-WebSearch: parser tests for the Responses-API hosted
    // `web_search_call` item + `url_citation` annotations. The fixture
    // exercises the full envelope: web_search_call (added + done), message
    // item with output_text annotations, and the response.completed event.
    // ---------------------------------------------------------------------

    #[test]
    fn parses_web_search_call_as_tool_call_envelope() {
        let fixture = include_str!("../../tests/fixtures/openai/web_search_call.sse");
        let events = parse_fixture("req-ws-1", fixture);

        // The web_search_call must surface as a tool call with
        // tool_id="web_search" so the renderer reuses ToolCallBlock.
        let starts: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ToolCallStart {
                    tool_call_id,
                    tool_id,
                    name,
                    ..
                } => Some((tool_call_id.clone(), tool_id.clone(), name.clone())),
                _ => None,
            })
            .collect();
        assert!(
            starts
                .iter()
                .any(|(_, id, n)| id == "web_search" && n == "web_search"),
            "expected a ToolCallStart with tool_id=name=web_search, got {starts:?}"
        );

        // The query must appear as a ToolCallDelta so the renderer can show
        // the search query as it streams.
        let deltas: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ToolCallDelta {
                    tool_call_id,
                    content,
                    ..
                } => Some((tool_call_id.clone(), content.clone())),
                _ => None,
            })
            .collect();
        assert!(
            deltas.iter().any(|(_, c)| c.contains("best picture 2025")),
            "expected a ToolCallDelta with the search query, got {deltas:?}"
        );

        // The complete event carries the query + status as JSON arguments.
        let completes: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ToolCallComplete {
                    tool_call_id,
                    arguments,
                    ..
                } => Some((tool_call_id.clone(), arguments.clone())),
                _ => None,
            })
            .collect();
        assert!(
            completes
                .iter()
                .any(|(_, args)| args.get("query").is_some() && args.get("status").is_some()),
            "expected ToolCallComplete with query+status, got {completes:?}"
        );
    }

    #[test]
    fn parses_response_output_text_as_content_deltas() {
        let fixture = include_str!("../../tests/fixtures/openai/web_search_call.sse");
        let events = parse_fixture("req-ws-text", fixture);

        let deltas: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ContentDelta {
                    block_id, content, ..
                } => Some((block_id.clone(), content.clone())),
                _ => None,
            })
            .collect();
        assert!(
            deltas
                .iter()
                .any(|(id, c)| id == "block-1" && c.contains("Anora")),
            "expected ContentDelta for block-1 with the answer text, got {deltas:?}"
        );

        assert!(
            events.iter().any(|e| matches!(
                e,
                ProviderEvent::ContentBlockStart { block_id, block_kind, .. }
                    if block_id == "block-1" && block_kind == "text"
            )),
            "expected ContentBlockStart for block-1 before the text deltas"
        );
    }

    #[test]
    fn parses_url_citation_annotations() {
        let fixture = include_str!("../../tests/fixtures/openai/web_search_call.sse");
        let events = parse_fixture("req-ws-2", fixture);

        let citations: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::Citation {
                    annotation,
                    block_id,
                    ..
                } => Some((block_id.clone(), annotation.clone())),
                _ => None,
            })
            .collect();

        assert!(
            !citations.is_empty(),
            "expected at least one Citation event from the web_search_call fixture"
        );
        let (block_id, annotation) = &citations[0];
        match annotation {
            ContentAnnotation::UrlCitation {
                url,
                title,
                start_index,
                end_index,
            } => {
                assert_eq!(url, "https://www.example.com/oscars-2025");
                assert_eq!(title, "Oscars 2025: Best Picture");
                assert_eq!(*start_index, 0);
                assert_eq!(*end_index, 46);
            }
        }
        // The block_id must be derived from output_index so the renderer
        // can bind the citation to the correct ContentBlock.
        assert!(
            block_id.starts_with("block-"),
            "block_id should be derived from output_index, got {block_id}"
        );
    }

    #[test]
    fn surfaces_search_cost_when_response_completes() {
        let fixture = include_str!("../../tests/fixtures/openai/web_search_call.sse");
        let events = parse_fixture("req-ws-3", fixture);

        let costs: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::SearchCost { tool_calls, .. } => Some(*tool_calls),
                _ => None,
            })
            .collect();
        assert_eq!(
            costs.len(),
            1,
            "expected exactly one SearchCost on response.completed, got {costs:?}"
        );
        assert_eq!(costs[0], 1, "one web_search_call completed in the fixture");
    }

    #[test]
    fn openrouter_search_uses_the_web_plugin_on_chat_completions() {
        let request = ProviderRequest {
            request_id: "req-or".into(),
            conversation_id: "conv-1".into(),
            model_id: "z-ai/glm-5.3".into(),
            messages: vec![],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![],
            generation_controls: None,
            response_format: None,
            web_search: Some(WebSearchRequest {
                enabled: true,
                search_context_size: Some(SearchContextSize::High),
                filters: Some(crate::schema::WebSearchFilters {
                    allowed_domains: Some(vec!["docs.rs".into()]),
                    blocked_domains: Some(vec!["reddit.com".into()]),
                }),
                external_web_access: Some(true),
                return_token_budget: None,
                user_location: None,
                include_sources: Some(true),
            }),
            continue_message_id: None,
        };
        let body = build_payload(&NormalizedRequest { request }, false, "openrouter");
        assert!(body.get("messages").is_some(), "chat-completions shape");
        assert!(body.get("input").is_none(), "not the Responses API");
        assert_eq!(body.pointer("/plugins/0/id"), Some(&json!("web")));
        assert_eq!(
            body.pointer("/plugins/0/include_domains/0"),
            Some(&json!("docs.rs"))
        );
        assert_eq!(
            body.pointer("/plugins/0/exclude_domains/0"),
            Some(&json!("reddit.com"))
        );
        assert_eq!(
            body.pointer("/web_search_options/search_context_size"),
            Some(&json!("high"))
        );
        let has_hosted_tool = body
            .get("tools")
            .and_then(|v| v.as_array())
            .is_some_and(|tools| {
                tools
                    .iter()
                    .any(|t| t.get("type") == Some(&json!("web_search")))
            });
        assert!(!has_hosted_tool, "no Responses-API web_search tool");
        assert!(body.get("include").is_none());
    }

    // Live, 2026-10-02: OpenRouter rejected `tools[5]` ("Tool type is
    // explicitly modeled and must match its strict schema") because the
    // renderer's hosted `web_search` definition rode along. The plugin
    // replaces it; function tools still go out.
    #[test]
    fn openrouter_search_drops_hosted_tool_definitions() {
        let tool = |name: &str, kind: ToolKind| ToolDefinition {
            tool_id: name.into(),
            name: name.into(),
            description: "d".into(),
            input_schema: json!({ "type": "object" }),
            kind: Some(kind),
            host_config: None,
            permission_level: Some(PermissionLevel::ReadOnly),
            display_group: None,
            tenant_scope: None,
        };
        let request = ProviderRequest {
            request_id: "req-or-tools".into(),
            conversation_id: "conv-1".into(),
            model_id: "z-ai/glm-5.3".into(),
            messages: vec![],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![
                tool("read_file", ToolKind::Function),
                tool("web_search", ToolKind::Hosted),
            ],
            generation_controls: None,
            response_format: None,
            web_search: Some(WebSearchRequest {
                enabled: true,
                search_context_size: None,
                filters: None,
                external_web_access: None,
                return_token_budget: None,
                user_location: None,
                include_sources: None,
            }),
            continue_message_id: None,
        };
        let body = build_payload(&NormalizedRequest { request }, false, "openrouter");
        let tools = body["tools"].as_array().expect("function tools still sent");
        assert_eq!(tools.len(), 1);
        assert_eq!(
            tools[0].pointer("/function/name"),
            Some(&json!("read_file"))
        );
        assert_eq!(body.pointer("/plugins/0/id"), Some(&json!("web")));
    }

    fn run_openrouter_parser(lines: &[&str]) -> Vec<ProviderEvent> {
        let mut parser = OpenAiParser::with_openrouter_search("or-1".into(), "latest tauri".into());
        let mut index = 1;
        let mut events = Vec::new();
        for line in lines {
            events.extend(parser.parse_chunk("req", line, &mut index));
        }
        events
    }

    #[test]
    fn openrouter_search_call_completes_with_its_sources() {
        let events = run_openrouter_parser(&[
            r#"{"choices":[{"index":0,"delta":{"content":"2.12 shipped."}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"annotations":[{"type":"url_citation","url_citation":{"url":"https://v2.tauri.app/release/","title":"Releases"}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        let completes: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ToolCallComplete {
                    tool_call_id,
                    arguments,
                    ..
                } => Some((tool_call_id.clone(), arguments.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(completes.len(), 1, "completed once, not again at finish");
        assert_eq!(completes[0].0, "or-1");
        assert_eq!(completes[0].1["query"], "latest tauri");
        assert_eq!(
            completes[0].1["sources"][0]["url"],
            "https://v2.tauri.app/release/"
        );
        let complete_at = events
            .iter()
            .position(|e| matches!(e, ProviderEvent::ToolCallComplete { .. }))
            .unwrap();
        let sources_at = events
            .iter()
            .position(|e| matches!(e, ProviderEvent::SearchSources { .. }))
            .unwrap();
        assert!(
            complete_at < sources_at,
            "sources attach to the completed call"
        );
    }

    #[test]
    fn openrouter_search_call_completes_even_without_citations() {
        let events = run_openrouter_parser(&[
            r#"{"choices":[{"index":0,"delta":{"content":"Nothing found."}}]}"#,
            r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        let done = events
            .iter()
            .find_map(|e| match e {
                ProviderEvent::ToolCallComplete {
                    tool_call_id,
                    arguments,
                    ..
                } => Some((tool_call_id.clone(), arguments.clone())),
                _ => None,
            })
            .expect("the search call never stays open");
        assert_eq!(done.0, "or-1");
        assert!(done.1.get("sources").is_none());
    }

    #[test]
    fn search_turns_pick_the_endpoint_their_search_lives_on() {
        // OpenAI's hosted tool: Responses API.
        assert_eq!(chat_endpoint(false, false, true, false), "responses");
        // OpenRouter's web plugin: chat-completions.
        assert_eq!(chat_endpoint(false, false, true, true), "chat/completions");
        // No search: chat-completions unless the preset forces Responses.
        assert_eq!(
            chat_endpoint(false, false, false, false),
            "chat/completions"
        );
        assert_eq!(chat_endpoint(false, true, false, false), "responses");
        assert_eq!(chat_endpoint(true, false, true, false), "chat/completions");
    }

    #[test]
    fn only_the_openrouter_provider_on_openrouter_hosts_search() {
        assert!(openrouter_hosts_search(
            "openrouter",
            Some("https://openrouter.ai/api/v1")
        ));
        assert!(!openrouter_hosts_search(
            "openai_compat",
            Some("https://openrouter.ai/api/v1")
        ));
        assert!(!openrouter_hosts_search(
            "openrouter",
            Some("https://my-proxy.example.com/v1")
        ));
        assert!(!openrouter_hosts_search("openrouter", None));
    }

    #[test]
    fn openrouter_url_citations_become_citations_and_sources_once() {
        let fixture = [
            r#"data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Tauri 2.12 shipped."}}]}"#,
            r#"data: {"choices":[{"index":0,"delta":{"annotations":[{"type":"url_citation","url_citation":{"url":"https://v2.tauri.app/release/","title":"Tauri releases","content":"…","start_index":0,"end_index":19}}]}}]}"#,
            r#"data: {"choices":[{"index":0,"delta":{"annotations":[{"type":"url_citation","url_citation":{"url":"https://v2.tauri.app/release/","title":"Tauri releases","start_index":0,"end_index":19}}]}}]}"#,
            r#"data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
            "data: [DONE]",
        ]
        .join("\n");
        let events = parse_fixture("req-cite", &fixture);
        let citations: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::Citation {
                    block_id,
                    annotation,
                    ..
                } => Some((block_id.clone(), annotation.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(citations.len(), 2);
        assert_eq!(citations[0].0, "block-0");
        let ContentAnnotation::UrlCitation {
            url,
            title,
            end_index,
            ..
        } = &citations[0].1;
        assert_eq!(url, "https://v2.tauri.app/release/");
        assert_eq!(title, "Tauri releases");
        assert_eq!(*end_index, 19);
        let sources: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::SearchSources { sources, .. } => Some(sources.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(sources.len(), 1, "a repeated URL is listed once");
        assert_eq!(sources[0][0]["url"], "https://v2.tauri.app/release/");
    }

    #[test]
    fn payload_builds_responses_api_when_web_search_enabled() {
        // When web_search is enabled, the payload must use `input` (Responses
        // API) instead of `messages` (chat completions), inject the hosted
        // web_search tool with the user-specified knobs, and add the include
        // directive when sources are requested.
        let request = ProviderRequest {
            request_id: "req-payload".into(),
            conversation_id: "conv-1".into(),
            model_id: "gpt-5".into(),
            messages: vec![Message {
                id: "m1".into(),
                conversation_id: "conv-1".into(),
                role: MessageRole::User,
                author_label: None,
                provider_message_id: None,
                request_id: None,
                interrupted_at: None,
                metadata: None,
                parts: vec![MessagePart {
                    id: "p1".into(),
                    message_id: "m1".into(),
                    index: 0,
                    kind: MessagePartKind::Text,
                    content: Some("What's the best restaurant in Paris?".into()),
                    mime_type: None,
                    tool_call_id: None,
                    artifact_id: None,
                    attachment_id: None,
                    blob_ref: None,
                    metadata: None,
                    created_at: "2026-06-28T00:00:00Z".into(),
                }],
                created_at: "2026-06-28T00:00:00Z".into(),
            }],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![],
            generation_controls: None,
            response_format: None,
            web_search: Some(WebSearchRequest {
                enabled: true,
                search_context_size: Some(SearchContextSize::Low),
                filters: Some(crate::schema::WebSearchFilters {
                    allowed_domains: Some(vec!["pubmed.ncbi.nlm.nih.gov".into()]),
                    blocked_domains: None,
                }),
                external_web_access: Some(true),
                return_token_budget: None,
                user_location: Some(crate::schema::UserLocation {
                    country: "FR".into(),
                    city: Some("Paris".into()),
                    region: None,
                }),
                include_sources: Some(true),
            }),
            continue_message_id: None,
        };

        let body = build_payload(&NormalizedRequest { request }, false, "openai");
        // Responses-API field shape, not chat-completions.
        assert!(
            body.get("input").is_some(),
            "must use Responses-API `input` field"
        );
        assert!(
            body.get("messages").is_none(),
            "must not emit chat-completions `messages`"
        );

        // Hosted tool injection.
        let tools = body
            .get("tools")
            .and_then(|v| v.as_array())
            .expect("tools array");
        let ws_tool = tools
            .iter()
            .find(|t| t.get("type").and_then(|v| v.as_str()) == Some("web_search"))
            .expect("web_search tool must be injected");
        assert_eq!(
            ws_tool.get("search_context_size").and_then(|v| v.as_str()),
            Some("low")
        );
        assert_eq!(
            ws_tool
                .pointer("/filters/allowed_domains/0")
                .and_then(|v| v.as_str()),
            Some("pubmed.ncbi.nlm.nih.gov")
        );
        assert_eq!(
            ws_tool.get("external_web_access").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            ws_tool
                .pointer("/user_location/approximate/country")
                .and_then(|v| v.as_str()),
            Some("FR")
        );

        // include directive when sources are requested.
        let includes = body
            .get("include")
            .and_then(|v| v.as_array())
            .expect("include array");
        assert!(
            includes
                .iter()
                .any(|v| v.as_str() == Some("web_search_call.action.sources")),
            "include must request sources when include_sources=true"
        );

        // Responses API rejects chat-completions-only fields.
        assert!(
            body.get("stream_options").is_none(),
            "must not send stream_options on Responses API"
        );
    }

    #[test]
    fn payload_omits_empty_domain_filter_arrays() {
        let request = ProviderRequest {
            request_id: "req-ws-empty-filters".into(),
            conversation_id: "conv-1".into(),
            model_id: "gpt-5".into(),
            messages: vec![],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![],
            generation_controls: None,
            response_format: None,
            web_search: Some(WebSearchRequest {
                enabled: true,
                search_context_size: None,
                filters: Some(crate::schema::WebSearchFilters {
                    allowed_domains: Some(vec![]),
                    blocked_domains: Some(vec![]),
                }),
                external_web_access: None,
                return_token_budget: None,
                user_location: None,
                include_sources: None,
            }),
            continue_message_id: None,
        };

        let body = build_payload(&NormalizedRequest { request }, false, "openai");
        let ws_tool = body
            .get("tools")
            .and_then(|v| v.as_array())
            .and_then(|tools| {
                tools
                    .iter()
                    .find(|t| t.get("type").and_then(|v| v.as_str()) == Some("web_search"))
            })
            .expect("web_search tool");
        assert!(
            ws_tool.get("filters").is_none(),
            "empty domain lists must be omitted — OpenAI rejects empty allowed_domains arrays"
        );
    }

    #[test]
    fn payload_responses_api_function_tools_use_flat_shape() {
        let request = ProviderRequest {
            request_id: "req-ws-tools".into(),
            conversation_id: "conv-1".into(),
            model_id: "gpt-5".into(),
            messages: vec![],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![ToolDefinition {
                tool_id: "create_artifact".into(),
                name: "create_artifact".into(),
                description: "Create an artifact".into(),
                input_schema: serde_json::json!({"type": "object"}),
                kind: Some(ToolKind::Function),
                host_config: None,
                permission_level: None,
                display_group: None,
                tenant_scope: None,
            }],
            generation_controls: None,
            response_format: None,
            web_search: Some(WebSearchRequest {
                enabled: true,
                search_context_size: None,
                filters: None,
                external_web_access: None,
                return_token_budget: None,
                user_location: None,
                include_sources: None,
            }),
            continue_message_id: None,
        };

        let body = build_payload(&NormalizedRequest { request }, false, "openai");
        let tools = body.get("tools").and_then(|v| v.as_array()).expect("tools");
        let fn_tool = tools
            .iter()
            .find(|t| t.get("type").and_then(|v| v.as_str()) == Some("function"))
            .expect("function tool");
        assert_eq!(
            fn_tool.get("name").and_then(|v| v.as_str()),
            Some("create_artifact")
        );
        assert!(
            fn_tool.get("function").is_none(),
            "Responses API uses flat function tool shape, not nested function object"
        );
    }

    #[test]
    fn payload_uses_chat_completions_when_web_search_disabled() {
        // Default path: no web_search on the request, so the payload stays
        // on chat-completions (`messages`) and emits no hosted tool.
        let request = ProviderRequest {
            request_id: "req-no-ws".into(),
            conversation_id: "conv-1".into(),
            model_id: "gpt-5".into(),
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

        let body = build_payload(&NormalizedRequest { request }, false, "openai");
        assert!(
            body.get("messages").is_some(),
            "chat-completions path keeps `messages`"
        );
        assert!(
            body.get("input").is_none(),
            "must not emit Responses-API `input`"
        );
        assert!(
            body.get("tools").is_none()
                || body
                    .get("tools")
                    .and_then(|v| v.as_array())
                    .is_none_or(|a| a.is_empty()),
            "must not inject hosted tools on the chat-completions path"
        );
    }

    #[test]
    fn hosted_tool_definition_serializes_as_provider_hosted_object() {
        // A ToolDefinition with `kind=Hosted` must serialize as a bare
        // provider-hosted object (e.g. `{"type":"web_search", ...}`) so it
        // can ride alongside function tools on the same `tools` array.
        let mut request = ProviderRequest {
            request_id: "req-hosted".into(),
            conversation_id: "conv-1".into(),
            model_id: "gpt-5".into(),
            messages: vec![],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![ToolDefinition {
                tool_id: "web_search".into(),
                name: "web_search".into(),
                description: "Hosted web search tool".into(),
                input_schema: json!({}),
                kind: Some(ToolKind::Hosted),
                host_config: Some(json!({ "search_context_size": "high" })),
                permission_level: Some(PermissionLevel::SideEffectful),
                display_group: None,
                tenant_scope: None,
            }],
            generation_controls: None,
            response_format: None,
            web_search: None,
            continue_message_id: None,
        };
        // Web search is not on the request itself, but the catalog is exposing
        // a hosted tool. build_payload should still emit it as a hosted tool
        // object, not a function tool.
        let body = build_payload(
            &NormalizedRequest {
                request: request.clone(),
            },
            false,
            "openai",
        );
        let tools = body
            .get("tools")
            .and_then(|v| v.as_array())
            .expect("tools array");
        assert_eq!(tools.len(), 1);
        assert_eq!(
            tools[0].get("type").and_then(|v| v.as_str()),
            Some("web_search")
        );
        assert_eq!(
            tools[0].get("search_context_size").and_then(|v| v.as_str()),
            Some("high"),
            "host_config fields must merge into the tool object"
        );

        // Sanity: a function-kind tool stays as a function tool.
        request.tool_definitions = vec![ToolDefinition {
            tool_id: "get_weather".into(),
            name: "get_weather".into(),
            description: "Get the weather".into(),
            input_schema: json!({"type": "object"}),
            kind: None,
            host_config: None,
            permission_level: None,
            display_group: None,
            tenant_scope: None,
        }];
        let body = build_payload(&NormalizedRequest { request }, false, "openai");
        let tools = body
            .get("tools")
            .and_then(|v| v.as_array())
            .expect("tools array");
        assert_eq!(
            tools[0].get("type").and_then(|v| v.as_str()),
            Some("function")
        );
        assert_eq!(
            tools[0].pointer("/function/name").and_then(|v| v.as_str()),
            Some("get_weather")
        );
    }

    #[test]
    fn aimlapi_listing_keeps_its_chat_completions_rows() {
        let chat = json!({ "id": "openai/gpt-5.4-mini", "type": "openai/chat-completions" });
        let messages = json!({ "id": "anthropic/claude-sonnet-4.6", "type": "anthropic/messages" });
        let image = json!({ "id": "flux/schnell", "type": "openai/image-generations" });
        let untyped = json!({ "id": "some/model" });
        assert!(!listed_for_another_endpoint("aimlapi", &chat));
        assert!(listed_for_another_endpoint("aimlapi", &messages));
        assert!(listed_for_another_endpoint("aimlapi", &image));
        assert!(!listed_for_another_endpoint("aimlapi", &untyped));
        // Every other provider lists as before.
        assert!(!listed_for_another_endpoint("openrouter", &messages));
        assert!(!listed_for_another_endpoint("vercel", &image));
    }

    #[test]
    fn model_listing_drops_only_known_non_chat_types() {
        assert!(listed_as_non_chat(
            &json!({ "id": "e", "type": "embedding" })
        ));
        assert!(listed_as_non_chat(&json!({ "id": "v", "type": "video" })));
        assert!(!listed_as_non_chat(
            &json!({ "id": "l", "type": "language" })
        ));
        assert!(!listed_as_non_chat(&json!({ "id": "c", "type": "chat" })));
        assert!(!listed_as_non_chat(&json!({ "id": "plain" })));
    }

    #[test]
    fn force_responses_payload_uses_input_field() {
        let request = ProviderRequest {
            request_id: "req-zen-gpt".into(),
            conversation_id: "conv-1".into(),
            model_id: "gpt-5.4".into(),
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

        let body = build_payload(&NormalizedRequest { request }, true, "openai");
        assert!(body.get("input").is_some());
        assert!(body.get("messages").is_none());
        assert!(body.get("stream_options").is_none());
    }

    #[test]
    fn official_openai_default_endpoint_hosts_web_search() {
        // Regression: when no custom base_url is configured, the adapter must
        // still recognize the official OpenAI endpoint as hosting web search.
        // Previously the check only inspected ctx.base_url, which is None by
        // default, and silently disabled search for official OpenAI users.
        let adapter = OpenAiAdapter::official();
        let ctx = crate::adapter::AdapterContext {
            api_key: Some("sk-test".into()),
            base_url: None,
            http: crate::transport::HttpClient::new(),
            local_only: false,
        };
        let resolved = base_url(&adapter, &ctx);
        assert_eq!(resolved, "https://api.openai.com/v1");
        assert!(
            endpoint_supports_hosted_search(Some(&resolved)),
            "official OpenAI default endpoint must host web search"
        );
    }

    // ---------------------------------------------------------------------
    // Responses-API function calls.
    //
    // Enabling web search switches the whole request to `/responses`, and the
    // request still declares every function tool — so on a web-search turn the
    // model is offered `write_html`, calls it, and the call arrives as a
    // `function_call` output item. Nothing parsed that shape, so the call was
    // dropped: the turn produced no visible text and no runnable tool call, and
    // ended silently. Turning web search *on* disabled every client-side tool.
    // ---------------------------------------------------------------------

    #[test]
    fn parses_a_responses_api_function_call() {
        let fixture = include_str!("../../tests/fixtures/openai/responses_function_call.sse");
        let events = parse_fixture("req-fc-1", fixture);

        let started = events.iter().any(|e| {
            matches!(
                e,
                ProviderEvent::ToolCallStart { tool_call_id, name, .. }
                    if tool_call_id == "call_write_1" && name == "write_html"
            )
        });
        assert!(
            started,
            "the function call must open a tool call envelope: {events:?}"
        );

        let completed = events.iter().find_map(|e| match e {
            ProviderEvent::ToolCallComplete {
                tool_call_id,
                arguments,
                ..
            } if tool_call_id == "call_write_1" => Some(arguments.clone()),
            _ => None,
        });
        let arguments = completed.expect("the function call must complete");
        assert_eq!(
            arguments.get("title").and_then(|v| v.as_str()),
            Some("Today"),
            "arguments must be parsed into an object the tool can consume"
        );
    }

    fn last_finish_reason(events: &[ProviderEvent]) -> Option<&str> {
        match events.last() {
            Some(ProviderEvent::MessageComplete { finish_reason, .. }) => Some(finish_reason),
            _ => None,
        }
    }

    fn raw_arguments_for<'a>(events: &'a [ProviderEvent], id: &str) -> Option<&'a str> {
        events.iter().find_map(|e| match e {
            ProviderEvent::ToolCallComplete {
                tool_call_id,
                arguments,
                ..
            } if tool_call_id == id => arguments.get("raw").and_then(|v| v.as_str()),
            _ => None,
        })
    }

    #[test]
    fn a_tool_call_cut_off_by_length_still_completes_and_reports_length() {
        let fixture = include_str!("../../tests/fixtures/openai/tool_call_length.sse");
        let events = parse_fixture("req-len", fixture);
        let raw = raw_arguments_for(&events, "call_doc_1")
            .expect("the cut-off call must complete with its partial arguments");
        assert!(raw.ends_with("Revenue grew"), "{raw}");
        assert_eq!(last_finish_reason(&events), Some("length"));
    }

    #[test]
    fn openrouter_native_finish_reason_length_is_reported_as_length() {
        let fixture = include_str!("../../tests/fixtures/openai/tool_call_native_length.sse");
        let events = parse_fixture("req-native", fixture);
        assert!(raw_arguments_for(&events, "call_doc_3").is_some());
        assert_eq!(last_finish_reason(&events), Some("length"));
    }

    #[test]
    fn a_responses_function_call_left_open_by_max_output_tokens_completes() {
        let fixture =
            include_str!("../../tests/fixtures/openai/responses_function_call_incomplete.sse");
        let events = parse_fixture("req-inc", fixture);
        let raw = raw_arguments_for(&events, "call_doc_2")
            .expect("the open call must complete with its partial arguments");
        assert!(raw.ends_with("Revenue grew"), "{raw}");
        assert_eq!(last_finish_reason(&events), Some("length"));
    }

    #[test]
    fn a_finished_tool_call_round_still_reports_stop() {
        let fixture = include_str!("../../tests/fixtures/openai/tool_call_single.sse");
        let events = parse_fixture("req-tc", fixture);
        assert_eq!(last_finish_reason(&events), Some("stop"));
    }

    #[test]
    fn parallel_tool_calls_complete_in_the_order_the_model_wrote_them() {
        // Enough calls that a hash-ordered drain would all but never come out
        // in order: a deck build writes a dozen add_slide calls in one round.
        let mut fixture = String::new();
        for i in 0..24 {
            fixture.push_str(&format!(
                "data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"tool_calls\":[{{\"index\":{i},\"id\":\"call_{i}\",\"function\":{{\"name\":\"add_slide\",\"arguments\":\"{{\\\"n\\\":{i}}}\"}}}}]}}}}]}}\n\n"
            ));
        }
        fixture.push_str(
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n",
        );
        let events = parse_fixture("req-order", &fixture);
        let ids: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ToolCallComplete { tool_call_id, .. } => Some(tool_call_id.as_str()),
                _ => None,
            })
            .collect();
        let expected: Vec<String> = (0..24).map(|i| format!("call_{i}")).collect();
        assert_eq!(ids, expected.iter().map(String::as_str).collect::<Vec<_>>());
    }

    #[test]
    fn reasoning_effort_uses_each_endpoint_s_field() {
        let controls = GenerationControls {
            temperature: None,
            top_p: None,
            max_tokens: None,
            stop_sequences: None,
            tool_choice: None,
            reasoning_effort: Some(crate::schema::ReasoningEffort::Low),
            parallel_tool_calls: None,
        };
        let mut chat = json!({});
        apply_controls(&mut chat, &controls, false, "openai", "gpt-5");
        assert_eq!(chat["reasoning_effort"], json!("low"));
        assert!(chat.get("reasoning").is_none());

        let mut openrouter = json!({});
        apply_controls(&mut openrouter, &controls, false, "openrouter", "gpt-5");
        assert_eq!(openrouter.pointer("/reasoning/effort"), Some(&json!("low")));
        assert!(openrouter.get("reasoning_effort").is_none());

        let mut responses = json!({});
        apply_controls(&mut responses, &controls, true, "openai", "gpt-5");
        assert_eq!(responses.pointer("/reasoning/effort"), Some(&json!("low")));
    }

    #[test]
    fn each_reasoning_effort_level_serializes_by_name() {
        use crate::schema::ReasoningEffort;
        for (effort, name) in [
            (ReasoningEffort::Low, "low"),
            (ReasoningEffort::Medium, "medium"),
            (ReasoningEffort::High, "high"),
        ] {
            let controls = GenerationControls {
                temperature: None,
                top_p: None,
                max_tokens: None,
                stop_sequences: None,
                tool_choice: None,
                reasoning_effort: Some(effort),
                parallel_tool_calls: None,
            };
            let mut chat = json!({});
            apply_controls(&mut chat, &controls, false, "openai", "o4-mini");
            assert_eq!(chat["reasoning_effort"], json!(name));
            let mut responses = json!({});
            apply_controls(&mut responses, &controls, true, "openai", "gpt-5.1");
            assert_eq!(responses.pointer("/reasoning/effort"), Some(&json!(name)));
        }
    }

    #[test]
    fn reasoning_effort_is_withheld_from_models_that_reject_it() {
        let controls = GenerationControls {
            temperature: None,
            top_p: None,
            max_tokens: None,
            stop_sequences: None,
            tool_choice: None,
            reasoning_effort: Some(crate::schema::ReasoningEffort::High),
            parallel_tool_calls: None,
        };
        for (provider, model) in [
            ("openai", "gpt-4o"),
            ("openai", "gpt-4.1-mini"),
            ("openai", "gpt-5-chat-latest"),
            ("openai", "gpt-5-pro"),
            ("openai", "o1-mini"),
            ("openai", "o1-preview"),
            ("openai", "gpt-4o-search-preview"),
            ("groq", "llama-3.3-70b-versatile"),
            ("deepseek", "deepseek-reasoner"),
            ("mistral", "magistral-medium-latest"),
            ("xai", "grok-4"),
            ("openai_compat", "qwen3-32b"),
        ] {
            for responses_api in [false, true] {
                let mut body = json!({});
                apply_controls(&mut body, &controls, responses_api, provider, model);
                assert!(body.get("reasoning_effort").is_none(), "{provider}/{model}");
                assert!(body.get("reasoning").is_none(), "{provider}/{model}");
            }
        }
        // OpenRouter drops the field itself for models without reasoning.
        let mut openrouter = json!({});
        apply_controls(
            &mut openrouter,
            &controls,
            false,
            "openrouter",
            "meta-llama/llama-3.3-70b",
        );
        assert_eq!(
            openrouter.pointer("/reasoning/effort"),
            Some(&json!("high"))
        );
    }

    #[test]
    fn openai_reasoning_models_are_recognised() {
        for model in [
            "o1",
            "o1-2024-12-17",
            "o3",
            "o3-mini",
            "o3-pro",
            "o4-mini",
            "gpt-5",
            "gpt-5-mini",
            "gpt-5-nano",
            "gpt-5.1",
            "gpt-5.2-codex",
            "gpt-6",
            "openai/gpt-5",
            "codex-mini-latest",
            "gpt-oss-120b",
            "openai/gpt-oss-20b",
        ] {
            assert!(openai_model_takes_reasoning_effort(model), "{model}");
        }
        for model in [
            "gpt-4o",
            "gpt-4.1",
            "gpt-3.5-turbo",
            "gpt-5-chat-latest",
            "gpt-5.1-chat-latest",
            "gpt-5-pro",
            "o1-mini",
            "o1-preview",
            "o3-deep-research",
            "omni-moderation-latest",
            "llama3.1",
            "",
        ] {
            assert!(!openai_model_takes_reasoning_effort(model), "{model}");
        }
    }

    #[test]
    fn parallel_tool_calls_false_is_sent_only_with_tools() {
        let controls = |parallel: Option<bool>| GenerationControls {
            temperature: None,
            top_p: None,
            max_tokens: None,
            stop_sequences: None,
            tool_choice: None,
            reasoning_effort: None,
            parallel_tool_calls: parallel,
        };
        for (responses_api, provider) in
            [(false, "openai"), (false, "openrouter"), (true, "openai")]
        {
            let mut with_tools = json!({"tools": [{"type": "function"}]});
            apply_controls(
                &mut with_tools,
                &controls(Some(false)),
                responses_api,
                provider,
                "gpt-5",
            );
            assert_eq!(
                with_tools["parallel_tool_calls"],
                json!(false),
                "{provider}"
            );

            let mut no_tools = json!({});
            apply_controls(
                &mut no_tools,
                &controls(Some(false)),
                responses_api,
                provider,
                "gpt-5",
            );
            assert!(no_tools.get("parallel_tool_calls").is_none());

            for unset in [None, Some(true)] {
                let mut body = json!({"tools": [{"type": "function"}]});
                apply_controls(
                    &mut body,
                    &controls(unset),
                    responses_api,
                    provider,
                    "gpt-5",
                );
                assert!(body.get("parallel_tool_calls").is_none());
            }
        }
    }

    #[test]
    fn responses_payload_names_the_limit_max_output_tokens() {
        let controls = GenerationControls {
            temperature: None,
            top_p: None,
            max_tokens: Some(1_000),
            stop_sequences: None,
            tool_choice: None,
            reasoning_effort: None,
            parallel_tool_calls: None,
        };
        let mut chat = json!({});
        apply_controls(&mut chat, &controls, false, "openai", "gpt-5");
        assert_eq!(chat["max_tokens"], json!(1_000));
        assert!(chat.get("max_output_tokens").is_none());

        let mut responses = json!({});
        apply_controls(&mut responses, &controls, true, "openai", "gpt-5");
        assert_eq!(responses["max_output_tokens"], json!(1_000));
        assert!(responses.get("max_tokens").is_none());
    }

    /// `call_id` is what the continuation echoes back; `id` (`fc_*`) only
    /// addresses the delta events. Emitting the wrong one produces a
    /// continuation the Responses API rejects.
    #[test]
    fn a_function_call_is_keyed_by_call_id_not_item_id() {
        let fixture = include_str!("../../tests/fixtures/openai/responses_function_call.sse");
        let events = parse_fixture("req-fc-2", fixture);
        assert!(
            !events.iter().any(|e| matches!(
                e,
                ProviderEvent::ToolCallStart { tool_call_id, .. } if tool_call_id == "fc_123"
            )),
            "the item id must not leak out as the tool call id"
        );
    }

    /// Hosted and client tools coexist in one response; parsing one must not
    /// consume the other.
    #[test]
    fn a_hosted_search_and_a_function_call_both_survive() {
        let fixture = include_str!("../../tests/fixtures/openai/responses_function_call.sse");
        let events = parse_fixture("req-fc-3", fixture);
        let ids: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ToolCallComplete { tool_call_id, .. } => Some(tool_call_id.as_str()),
                _ => None,
            })
            .collect();
        assert!(ids.contains(&"ws_abc"), "hosted search lost: {ids:?}");
        assert!(ids.contains(&"call_write_1"), "function call lost: {ids:?}");
    }

    /// Display only — `output_item.done` carries the full argument string, so a
    /// stream with no deltas still completes. But when they do arrive they must
    /// bind to the call the renderer opened.
    #[test]
    fn streamed_arguments_bind_to_the_open_call() {
        let fixture = include_str!("../../tests/fixtures/openai/responses_function_call.sse");
        let events = parse_fixture("req-fc-4", fixture);
        let deltas: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ToolCallDelta {
                    tool_call_id,
                    content,
                    ..
                } if tool_call_id == "call_write_1" => Some(content.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(deltas.concat(), "{\"title\":\"Today\"}");
    }

    // ---------------------------------------------------------------------
    // The continuation. `/responses` does not accept an assistant message
    // carrying `tool_calls`, nor a `{"role":"tool"}` message — it wants flat
    // `function_call` / `function_call_output` items keyed by `call_id`. Without
    // this, parsing the call above would only move the failure one round later.
    // ---------------------------------------------------------------------

    #[test]
    fn tool_results_become_function_call_output_items() {
        let input = to_responses_input(vec![
            json!({"role": "user", "content": "make it"}),
            json!({
                "role": "assistant",
                "content": Value::Null,
                "tool_calls": [{
                    "id": "call_write_1",
                    "type": "function",
                    "function": {"name": "write_html", "arguments": "{\"title\":\"Today\"}"}
                }]
            }),
            json!({"role": "tool", "tool_call_id": "call_write_1", "content": "ok"}),
        ]);

        assert_eq!(input[0]["role"], "user");

        assert_eq!(input[1]["type"], "function_call");
        assert_eq!(input[1]["call_id"], "call_write_1");
        assert_eq!(input[1]["name"], "write_html");
        assert_eq!(input[1]["arguments"], "{\"title\":\"Today\"}");
        assert!(
            input[1].get("role").is_none(),
            "a function_call is an item, not a message"
        );

        assert_eq!(input[2]["type"], "function_call_output");
        assert_eq!(input[2]["call_id"], "call_write_1");
        assert_eq!(input[2]["output"], "ok");
    }

    /// Text emitted alongside the calls is a separate item and keeps its place
    /// ahead of them.
    #[test]
    fn assistant_text_alongside_a_call_survives_in_order() {
        let input = to_responses_input(vec![json!({
            "role": "assistant",
            "content": "writing it now",
            "tool_calls": [{
                "id": "call_1",
                "type": "function",
                "function": {"name": "write_html", "arguments": "{}"}
            }]
        })]);
        assert_eq!(input.len(), 2);
        assert_eq!(input[0]["role"], "assistant");
        assert_eq!(input[0]["content"], "writing it now");
        assert_eq!(input[1]["type"], "function_call");
    }

    /// `content: null` is legal in chat-completions and rejected by `/responses`.
    #[test]
    fn a_null_content_message_is_not_sent_as_null() {
        let input = to_responses_input(vec![json!({"role": "assistant", "content": Value::Null})]);
        assert_eq!(input[0]["content"], "");
    }

    /// Ordinary turns are the common case and must pass through untouched.
    #[test]
    fn plain_messages_are_unchanged() {
        let messages = vec![
            json!({"role": "system", "content": "be brief"}),
            json!({"role": "user", "content": "hi"}),
        ];
        assert_eq!(to_responses_input(messages.clone()), messages);
    }

    #[test]
    fn payload_includes_image_url_for_hydrated_png() {
        let request = ProviderRequest {
            request_id: "req-vision".into(),
            conversation_id: "conv-1".into(),
            model_id: "gpt-4o".into(),
            messages: vec![Message {
                id: "m1".into(),
                conversation_id: "conv-1".into(),
                role: MessageRole::User,
                author_label: None,
                provider_message_id: None,
                request_id: None,
                interrupted_at: None,
                metadata: None,
                parts: vec![
                    MessagePart {
                        id: "p1".into(),
                        message_id: "m1".into(),
                        index: 0,
                        kind: MessagePartKind::Text,
                        content: Some("what is this?".into()),
                        mime_type: None,
                        tool_call_id: None,
                        artifact_id: None,
                        attachment_id: None,
                        blob_ref: None,
                        metadata: None,
                        created_at: "2026-01-01T00:00:00Z".into(),
                    },
                    MessagePart {
                        id: "p2".into(),
                        message_id: "m1".into(),
                        index: 1,
                        kind: MessagePartKind::Image,
                        content: Some("QUJD".into()), // "ABC" base64
                        mime_type: Some("image/png".into()),
                        tool_call_id: None,
                        artifact_id: None,
                        attachment_id: Some("att-1".into()),
                        blob_ref: None,
                        metadata: None,
                        created_at: "2026-01-01T00:00:00Z".into(),
                    },
                ],
                created_at: "2026-01-01T00:00:00Z".into(),
            }],
            system_prompt: None,
            developer_prompt: None,
            attachments: Some(vec!["att-1".into()]),
            tool_definitions: vec![],
            generation_controls: None,
            response_format: None,
            web_search: None,
            continue_message_id: None,
        };
        let normalized = crate::normalize::validate(request).expect("valid");
        let body = build_payload(&normalized, false, "openai");
        let content = body
            .pointer("/messages/0/content")
            .and_then(|v| v.as_array())
            .expect("multimodal content array");
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[1]["type"], "image_url");
        assert_eq!(
            content[1]
                .pointer("/image_url/url")
                .and_then(|v| v.as_str()),
            Some("data:image/png;base64,QUJD")
        );
    }

    #[test]
    fn to_responses_input_converts_image_url_parts() {
        let input = to_responses_input(vec![json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "describe" },
                { "type": "image_url", "image_url": { "url": "data:image/png;base64,QUJD" } }
            ]
        })]);
        assert_eq!(input[0]["content"][0]["type"], "input_text");
        assert_eq!(input[0]["content"][1]["type"], "input_image");
        assert_eq!(
            input[0]["content"][1]["image_url"],
            "data:image/png;base64,QUJD"
        );
    }

    #[test]
    fn to_responses_input_converts_file_parts_to_input_file() {
        let input = to_responses_input(vec![json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "summarise" },
                { "type": "file", "file": {
                    "filename": "report.pdf",
                    "file_data": "data:application/pdf;base64,JVBERi0="
                } }
            ]
        })]);
        assert_eq!(input[0]["content"][0]["type"], "input_text");
        assert_eq!(
            input[0]["content"][1],
            json!({
                "type": "input_file",
                "filename": "report.pdf",
                "file_data": "data:application/pdf;base64,JVBERi0=",
            })
        );
    }

    /// 1x1 PNG, base64-encoded (same bytes the desktop crate's `vision.rs`
    /// sniff test uses).
    const ONE_PIXEL_PNG_B64: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVQI12P4z8AAAAADAAEABf7U7wAAAABJRU5ErkJggg==";

    #[test]
    fn parse_image_response_decodes_b64_json_and_sniffs_png() {
        let value = json!({
            "data": [{ "b64_json": ONE_PIXEL_PNG_B64, "revised_prompt": "a red circle" }]
        });
        let result = parse_image_response(&value).expect("decode should succeed");
        assert_eq!(result.mime_type, "image/png");
        assert_eq!(result.bytes.len(), 70);
        assert!(!result.bytes.is_empty());
    }

    #[test]
    fn parse_image_response_rejects_url_shape() {
        let value = json!({
            "data": [{ "url": "https://example.com/generated.png" }]
        });
        let err = parse_image_response(&value).expect_err("url responses are unsupported");
        assert!(
            err.message.contains("URL"),
            "expected the error to explain URL responses are unsupported: {}",
            err.message
        );
    }

    #[test]
    fn parse_image_response_reports_unexpected_shape() {
        let value = json!({ "error": { "message": "invalid_request" } });
        let err = parse_image_response(&value).expect_err("missing data[0] should error");
        assert!(
            err.message.contains("error"),
            "expected the error to name the actual top-level keys: {}",
            err.message
        );
    }

    #[test]
    fn parse_image_response_rejects_oversized_payload() {
        // Build a base64 payload whose decoded size exceeds the 20MiB cap.
        use base64::Engine;
        let oversized = vec![0u8; crate::image_generation::IMAGE_GENERATION_MAX_BYTES + 1];
        let b64 = base64::engine::general_purpose::STANDARD.encode(&oversized);
        let value = json!({ "data": [{ "b64_json": b64 }] });
        let err = parse_image_response(&value).expect_err("oversized payload should be rejected");
        assert!(
            err.message.contains("exceeds"),
            "expected a size-cap error: {}",
            err.message
        );
    }

    // -------------------------------------------------------------------
    // t1-6 M1: generate_embeddings / OpenAI-shaped response decoding.
    // -------------------------------------------------------------------

    #[test]
    fn embeddings_response_decodes_successfully() {
        let value = json!({
            "object": "list",
            "data": [
                { "object": "embedding", "index": 0, "embedding": [0.1, 0.2, 0.3] },
                { "object": "embedding", "index": 1, "embedding": [0.4, 0.5, 0.6] },
            ],
            "model": "text-embedding-3-small",
            "usage": { "prompt_tokens": 8, "total_tokens": 8 },
        });
        let result = crate::embeddings::parse_openai_style_embeddings_response(
            "openai",
            &value,
            2,
            "text-embedding-3-small".to_string(),
        )
        .expect("well-formed response should decode");
        assert_eq!(
            result.vectors,
            vec![vec![0.1, 0.2, 0.3], vec![0.4, 0.5, 0.6]]
        );
    }

    #[test]
    fn embeddings_response_out_of_order_index_is_sorted() {
        let value = json!({
            "data": [
                { "index": 1, "embedding": [0.4, 0.5] },
                { "index": 0, "embedding": [0.1, 0.2] },
            ],
        });
        let result = crate::embeddings::parse_openai_style_embeddings_response(
            "openai",
            &value,
            2,
            "text-embedding-3-small".to_string(),
        )
        .expect("out-of-order data should still decode");
        assert_eq!(result.vectors, vec![vec![0.1, 0.2], vec![0.4, 0.5]]);
    }

    #[test]
    fn embeddings_response_rejects_malformed_shape() {
        let value = json!({ "error": { "message": "invalid_request_error" } });
        let err = crate::embeddings::parse_openai_style_embeddings_response(
            "openai",
            &value,
            1,
            "text-embedding-3-small".to_string(),
        )
        .expect_err("a response with no data array should error clearly");
        assert!(
            err.message.contains("openai"),
            "error should name the provider: {}",
            err.message
        );
    }

    #[test]
    fn embeddings_response_rejects_count_mismatch() {
        let value = json!({
            "data": [{ "index": 0, "embedding": [0.1, 0.2] }],
        });
        let err = crate::embeddings::parse_openai_style_embeddings_response(
            "openai",
            &value,
            2,
            "text-embedding-3-small".to_string(),
        )
        .expect_err("1 vector for 2 inputs should be rejected");
        assert!(err.message.contains('2'));
    }

    /// Manual QA helper: a real, non-mocked call to OpenAI's `/embeddings`
    /// endpoint. Mirrors `openai_live_generate_image` below — `#[ignore]`d so
    /// `cargo test` never spends real money or needs network by default.
    ///
    /// Run with: `OPENAI_API_KEY=... cargo test -p provider-core openai_live_generate_embeddings -- --ignored`
    #[tokio::test]
    #[ignore = "requires OPENAI_API_KEY and network"]
    async fn openai_live_generate_embeddings() {
        let key = std::env::var("OPENAI_API_KEY").expect("OPENAI_API_KEY must be set");
        let model_id = crate::embeddings::default_embedding_model("openai")
            .expect("openai has a default embedding model")
            .to_string();

        let adapter = OpenAiAdapter::official();
        let ctx = AdapterContext {
            api_key: Some(key),
            base_url: None,
            http: crate::transport::HttpClient::new(),
            local_only: false,
        };
        let request = crate::schema::EmbeddingRequest {
            model_id,
            inputs: vec!["hello world".to_string(), "a second input".to_string()],
        };

        let result = adapter
            .generate_embeddings(request, &ctx)
            .await
            .expect("generate_embeddings should succeed against the real API");
        assert_eq!(result.vectors.len(), 2);
        assert!(!result.vectors[0].is_empty());
    }

    /// Manual QA helper (t0-8 M3 follow-up): a real, non-mocked call to
    /// OpenAI's image-generation endpoint, same shape as
    /// `opencode_zen::tests::zen_live_validate_and_list_models` — `#[ignore]`d
    /// so `cargo test` never spends real money or needs network by default.
    ///
    /// `OPENAI_IMAGE_MODEL` lets this be pointed at a different model than
    /// `image_generation::default_image_model("openai")` without editing the
    /// test — useful the day that default needs bumping and you want to
    /// confirm the replacement works before changing it.
    ///
    /// Run with: `OPENAI_API_KEY=... cargo test -p provider-core openai_live_generate_image -- --ignored`
    #[tokio::test]
    #[ignore = "requires OPENAI_API_KEY and network"]
    async fn openai_live_generate_image() {
        let key = std::env::var("OPENAI_API_KEY").expect("OPENAI_API_KEY must be set");
        let model_id = std::env::var("OPENAI_IMAGE_MODEL").unwrap_or_else(|_| {
            crate::image_generation::default_image_model("openai")
                .expect("openai has a default image model")
                .to_string()
        });

        let adapter = OpenAiAdapter::official();
        let ctx = AdapterContext {
            api_key: Some(key),
            base_url: None,
            http: crate::transport::HttpClient::new(),
            local_only: false,
        };
        let request = crate::schema::ImageGenerationRequest {
            prompt: "a small red circle on a plain white background".to_string(),
            size: None,
            model_id,
        };

        let result = adapter
            .generate_image(request, &ctx)
            .await
            .expect("generate_image should succeed against the real API");
        assert!(
            !result.bytes.is_empty(),
            "expected a non-empty image payload"
        );
        assert!(
            result.mime_type.starts_with("image/"),
            "expected an image MIME type, got {}",
            result.mime_type
        );
    }
}

#[cfg(test)]
mod deepseek_payload_tests {
    use super::*;
    use crate::schema::{Message, MessagePart, MessagePartKind, MessageRole, ToolDefinition};

    fn part(message_id: &str, index: u32, kind: MessagePartKind, content: &str) -> MessagePart {
        MessagePart {
            id: format!("{message_id}-{index}"),
            message_id: message_id.into(),
            index,
            kind,
            content: Some(content.into()),
            mime_type: None,
            tool_call_id: None,
            artifact_id: None,
            attachment_id: None,
            blob_ref: None,
            metadata: None,
            created_at: "2026-10-04T00:00:00Z".into(),
        }
    }

    fn message(id: &str, role: MessageRole, parts: Vec<MessagePart>) -> Message {
        Message {
            id: id.into(),
            conversation_id: "c".into(),
            role,
            author_label: None,
            provider_message_id: None,
            request_id: None,
            interrupted_at: None,
            metadata: None,
            parts,
            created_at: "2026-10-04T00:00:00Z".into(),
        }
    }

    /// A finished first turn (answer only, as the renderer re-sends it), then
    /// a tool round in progress: the model reasoned, called a tool, and the
    /// result came back.
    fn request() -> ProviderRequest {
        let mut tool_call = part(
            "a2",
            1,
            MessagePartKind::ToolCall,
            r#"{"expression":"17*23"}"#,
        );
        tool_call.tool_call_id = Some("call_1".into());
        tool_call.metadata = Some(json!({"name": "calculator"}));
        let mut tool_result = part("t1", 0, MessagePartKind::ToolResult, "391");
        tool_result.tool_call_id = Some("call_1".into());

        ProviderRequest {
            request_id: "r".into(),
            conversation_id: "c".into(),
            model_id: "deepseek-flash".into(),
            messages: vec![
                message(
                    "u1",
                    MessageRole::User,
                    vec![part("u1", 0, MessagePartKind::Text, "hi")],
                ),
                message(
                    "a1",
                    MessageRole::Assistant,
                    vec![part("a1", 0, MessagePartKind::Text, "Hello!")],
                ),
                message(
                    "u2",
                    MessageRole::User,
                    vec![part("u2", 0, MessagePartKind::Text, "17 x 23?")],
                ),
                message(
                    "a2",
                    MessageRole::Assistant,
                    vec![
                        part("a2", 0, MessagePartKind::Reasoning, "Use the calculator."),
                        tool_call,
                    ],
                ),
                message("t1", MessageRole::Tool, vec![tool_result]),
            ],
            system_prompt: Some("You are Conduit.".into()),
            developer_prompt: Some("Cite sources.".into()),
            attachments: None,
            tool_definitions: vec![serde_json::from_value::<ToolDefinition>(json!({
                "toolId": "calculator",
                "name": "calculator",
                "description": "Evaluate arithmetic",
                "inputSchema": {"type": "object"},
            }))
            .expect("tool definition")],
            generation_controls: None,
            response_format: None,
            web_search: None,
            continue_message_id: None,
        }
    }

    fn messages(provider: &str) -> Vec<Value> {
        let body = build_payload(&NormalizedRequest { request: request() }, false, provider);
        body["messages"]
            .as_array()
            .expect("chat-completions messages")
            .clone()
    }

    #[test]
    fn deepseek_gets_reasoning_back_on_every_assistant_message() {
        let msgs = messages("deepseek");
        let assistants: Vec<&Value> = msgs.iter().filter(|m| m["role"] == "assistant").collect();
        assert_eq!(assistants.len(), 2);
        // A turn re-sent as its answer only: the field is present, and empty.
        assert_eq!(assistants[0]["reasoning_content"], json!(""));
        assert_eq!(assistants[0]["content"], json!("Hello!"));
        // The tool round: its reasoning goes back in DeepSeek's field, not as text.
        assert_eq!(
            assistants[1]["reasoning_content"],
            json!("Use the calculator.")
        );
        assert_eq!(assistants[1]["content"], Value::Null);
        assert_eq!(
            assistants[1]["tool_calls"][0]["function"]["name"],
            "calculator"
        );
    }

    #[test]
    fn deepseek_gets_one_system_message_and_no_developer_role() {
        let msgs = messages("deepseek");
        assert!(msgs.iter().all(|m| m["role"] != "developer"));
        let systems: Vec<&Value> = msgs.iter().filter(|m| m["role"] == "system").collect();
        assert_eq!(systems.len(), 1);
        assert_eq!(
            systems[0]["content"],
            json!("You are Conduit.\n\nCite sources.")
        );
    }

    #[test]
    fn other_providers_are_unchanged() {
        for provider in ["openai", "openrouter", "groq", "mistral"] {
            let msgs = messages(provider);
            assert!(
                msgs.iter().all(|m| m.get("reasoning_content").is_none()),
                "{provider} must not get reasoning_content"
            );
            assert!(
                msgs.iter().any(|m| m["role"] == "developer"),
                "{provider} keeps developer"
            );
            // Reasoning is never replayed as visible text.
            let tool_round = msgs
                .iter()
                .find(|m| m["role"] == "assistant" && m.get("tool_calls").is_some())
                .unwrap();
            assert_eq!(tool_round["content"], Value::Null, "{provider}");
        }
    }

    /// One user message with a question and a hydrated PNG, sent to DeepSeek
    /// the way the desktop crate does: the vision gate first, then the payload.
    fn image_messages(model_id: &str) -> Vec<Value> {
        let mut image = part("u1", 1, MessagePartKind::Image, "QUJD");
        image.mime_type = Some("image/png".into());
        image.attachment_id = Some("att-1".into());
        let mut request = ProviderRequest {
            model_id: model_id.into(),
            messages: vec![message(
                "u1",
                MessageRole::User,
                vec![
                    part("u1", 0, MessagePartKind::Text, "What is in this picture?"),
                    image,
                ],
            )],
            attachments: Some(vec!["att-1".into()]),
            ..request()
        };
        if !crate::vision::model_accepts_images("deepseek", model_id) {
            crate::vision::strip_user_attachment_parts(&mut request);
        }
        let normalized = crate::normalize::validate(request).expect("valid");
        build_payload(&normalized, false, "deepseek")["messages"]
            .as_array()
            .expect("chat-completions messages")
            .clone()
    }

    #[test]
    fn deepseek_vision_model_gets_an_image_url_part() {
        let msgs = image_messages("deepseek-v4-flash");
        let user = msgs.iter().find(|m| m["role"] == "user").expect("user");
        let content = user["content"].as_array().expect("multimodal content");
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[1]["type"], "image_url");
        assert_eq!(content[1]["image_url"]["url"], "data:image/png;base64,QUJD");
    }

    #[test]
    fn deepseek_text_only_model_gets_no_image() {
        for model in ["deepseek-v4-pro", "deepseek-chat"] {
            let msgs = image_messages(model);
            let user = msgs.iter().find(|m| m["role"] == "user").expect("user");
            assert!(
                !user.to_string().contains("image_url"),
                "{model} must stay text-only: {user}"
            );
            assert!(user.to_string().contains("What is in this picture?"));
        }
    }

    fn cache_marks(body: &Value) -> usize {
        body.to_string().matches("cache_control").count()
    }

    #[test]
    fn openrouter_claude_gets_cache_breakpoints() {
        let mut request = request();
        request.model_id = "anthropic/claude-sonnet-4.5".into();
        let body = build_payload(&NormalizedRequest { request }, false, "openrouter");
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(
            msgs[0]["content"],
            json!([{"type": "text", "text": "You are Conduit.", "cache_control": {"type": "ephemeral"}}])
        );
        let users: Vec<&Value> = msgs.iter().filter(|m| m["role"] == "user").collect();
        assert_eq!(users.len(), 2);
        for user in users {
            assert_eq!(
                user["content"][0]["cache_control"],
                json!({"type": "ephemeral"})
            );
        }
        assert_eq!(cache_marks(&body), 3);
        assert!(cache_marks(&body) <= 4);
    }

    #[test]
    fn cache_breakpoints_are_only_for_claude_on_openrouter() {
        for (provider, model) in [
            ("openrouter", "openai/gpt-5"),
            ("openai", "anthropic/claude-sonnet-4.5"),
            ("openai", "gpt-5"),
            ("deepseek", "deepseek-flash"),
        ] {
            let mut request = request();
            request.model_id = model.into();
            let body = build_payload(&NormalizedRequest { request }, false, provider);
            assert_eq!(cache_marks(&body), 0, "{provider}/{model}: {body}");
        }
    }
}
