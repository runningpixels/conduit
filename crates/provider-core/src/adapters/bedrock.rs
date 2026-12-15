//! Amazon Bedrock with a Bedrock API key (no AWS request signing).
//!
//! Bedrock serves two wire formats Conduit already speaks, both keyed with
//! the API key:
//! - Claude: the Anthropic Messages API at
//!   `https://bedrock-runtime.{region}.amazonaws.com/anthropic/v1/messages`
//!   (`x-api-key`), with an inference-profile id such as
//!   `us.anthropic.claude-…` as the model. Served for current Claude models.
//! - Other vendors (Mistral, DeepSeek, Qwen, GLM, Kimi, gpt-oss, Gemma,
//!   MiniMax…): OpenAI chat completions at `…/openai/v1/chat/completions`
//!   (`Authorization: Bearer`).
//!
//! Llama, Nova, DeepSeek-R1 and older Claude models are reachable only through
//! Bedrock's Converse API (binary event-stream framing), which this adapter
//! does not speak, so they are left out of the model list.
//!
//! The model list comes from the bundled models.dev snapshot: Bedrock's own
//! listing is on its control plane, which may not accept API keys.
//!
//! The settings "Base URL" field holds the region, either bare
//! (`eu-west-1`) or as the runtime URL; see [`runtime_host`].

use crate::adapter::{AdapterContext, ModelInfo, ProviderAdapter};
use crate::adapters::anthropic::AnthropicAdapter;
use crate::adapters::openai::OpenAiAdapter;
use crate::error::fatal;
use crate::schema::{ProviderError, ProviderEvent, ProviderRequest};
use async_trait::async_trait;
use futures::stream::Stream;
use std::pin::Pin;
use tokio_util::sync::CancellationToken;

/// The runtime URL for the default region, shown and seeded in settings.
pub const BEDROCK_DEFAULT_ENDPOINT: &str = "https://bedrock-runtime.us-east-1.amazonaws.com";

const MISSING_REGION: &str =
    "Set your AWS region (for example us-east-1) in the Base URL field in Settings → Providers.";

pub struct BedrockAdapter {
    openai: OpenAiAdapter,
}

impl BedrockAdapter {
    pub fn new() -> Self {
        Self {
            openai: OpenAiAdapter::preset(
                "bedrock",
                "Amazon Bedrock",
                BEDROCK_DEFAULT_ENDPOINT,
                false,
                false,
                &[],
                true,
                false,
            ),
        }
    }
}

impl Default for BedrockAdapter {
    fn default() -> Self {
        Self::new()
    }
}

/// `https://bedrock-runtime.{region}.amazonaws.com` from a bare region
/// (`us-east-1`, `us-gov-west-1`) or any URL on that host (a VPC or FIPS
/// endpoint is kept as given, without its path). `None` when empty.
pub fn runtime_host(raw: Option<&str>) -> Option<String> {
    let value = raw.map(str::trim).unwrap_or_default().trim_end_matches('/');
    if value.is_empty() {
        return None;
    }
    if !value.contains("://") {
        let region_like = value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && value.contains('-');
        return region_like.then(|| format!("https://bedrock-runtime.{value}.amazonaws.com"));
    }
    let parsed = url::Url::parse(value).ok()?;
    let host = parsed.host_str()?;
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{host}{port}", parsed.scheme()))
}

/// Claude goes to the Messages route; everything else to chat completions.
fn is_claude(model_id: &str) -> bool {
    model_id.contains("anthropic.claude")
}

/// Bundled models this adapter can reach: current Claude on the Messages
/// route and the chat-completions vendors. Converse-only families are left
/// out (see the module doc).
pub fn listable(model_id: &str) -> bool {
    let id = model_id.to_ascii_lowercase();
    if id.contains("anthropic.claude") {
        // The Messages route serves Haiku 4.5, Opus 4.7/4.8 and the 5.x line.
        return ["claude-haiku-4-5", "claude-opus-4-7", "claude-opus-4-8"]
            .iter()
            .any(|m| id.contains(m))
            || id.contains("claude-fable")
            || ["claude-opus-5", "claude-sonnet-5", "claude-haiku-5"]
                .iter()
                .any(|m| id.contains(m));
    }
    const CONVERSE_ONLY: &[&str] = &[
        "meta.llama",
        "amazon.",
        "deepseek.r1",
        "writer.",
        "pixtral",
        "voxtral",
        "mistral.mistral-7b",
        "mistral.mixtral",
        "cohere.",
        "ai21.",
        "stability.",
        "embed",
    ];
    !CONVERSE_ONLY.iter().any(|m| id.contains(m))
}

fn with_base(ctx: &AdapterContext, base: String) -> AdapterContext {
    let mut ctx = ctx.clone();
    ctx.base_url = Some(base);
    ctx
}

#[async_trait]
impl ProviderAdapter for BedrockAdapter {
    fn id(&self) -> &'static str {
        "bedrock"
    }

    fn display_name(&self) -> &'static str {
        "Amazon Bedrock"
    }

    /// No cheap call proves a Bedrock API key without spending tokens (the
    /// runtime has no model listing), so this checks the settings are
    /// complete; the first message reports a rejected key.
    async fn validate_credentials(&self, ctx: &AdapterContext) -> Result<(), ProviderError> {
        if ctx.api_key.as_deref().is_none_or(|k| k.trim().is_empty()) {
            return Err(crate::adapters::missing_key());
        }
        runtime_host(ctx.base_url.as_deref()).ok_or_else(|| fatal(MISSING_REGION))?;
        Ok(())
    }

    async fn list_models(&self, ctx: &AdapterContext) -> Result<Vec<ModelInfo>, ProviderError> {
        runtime_host(ctx.base_url.as_deref()).ok_or_else(|| fatal(MISSING_REGION))?;
        Ok(crate::pricing::snapshot_models("bedrock", listable))
    }

    async fn stream_chat(
        &self,
        request: ProviderRequest,
        ctx: AdapterContext,
        cancel: CancellationToken,
    ) -> Result<Pin<Box<dyn Stream<Item = ProviderEvent> + Send>>, ProviderError> {
        let host = runtime_host(ctx.base_url.as_deref()).ok_or_else(|| fatal(MISSING_REGION))?;
        if is_claude(&request.model_id) {
            let ctx = with_base(&ctx, format!("{host}/anthropic"));
            AnthropicAdapter.stream_chat(request, ctx, cancel).await
        } else {
            let ctx = with_base(&ctx, format!("{host}/openai/v1"));
            self.openai.stream_chat(request, ctx, cancel).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_or_url_becomes_the_runtime_host() {
        let want = "https://bedrock-runtime.eu-west-1.amazonaws.com";
        for raw in [
            "eu-west-1",
            " eu-west-1 ",
            "https://bedrock-runtime.eu-west-1.amazonaws.com",
            "https://bedrock-runtime.eu-west-1.amazonaws.com/",
            "https://bedrock-runtime.eu-west-1.amazonaws.com/openai/v1",
        ] {
            assert_eq!(runtime_host(Some(raw)).as_deref(), Some(want), "{raw}");
        }
        assert_eq!(
            runtime_host(Some("us-gov-west-1")).as_deref(),
            Some("https://bedrock-runtime.us-gov-west-1.amazonaws.com")
        );
        assert_eq!(runtime_host(None), None);
        assert_eq!(runtime_host(Some("")), None);
        assert_eq!(runtime_host(Some("not a region")), None);
    }

    #[test]
    fn converse_only_and_older_claude_models_are_not_listed() {
        for id in [
            "us.anthropic.claude-sonnet-5-5",
            "global.anthropic.claude-opus-4-8",
            "anthropic.claude-haiku-4-5-20251001-v1:0",
            "mistral.mistral-large-3-675b-instruct",
            "deepseek.v3.2",
            "openai.gpt-oss-120b-1:0",
            "qwen.qwen3-32b-v1:0",
        ] {
            assert!(listable(id), "{id} should be listed");
        }
        for id in [
            "us.anthropic.claude-sonnet-4-6",
            "anthropic.claude-opus-4-1-20250805-v1:0",
            "us.meta.llama4-maverick-17b-instruct-v1:0",
            "us.amazon.nova-pro-v1:0",
            "us.deepseek.r1-v1:0",
            "mistral.pixtral-large-2502-v1:0",
        ] {
            assert!(!listable(id), "{id} should not be listed");
        }
    }

    #[test]
    fn bundled_list_has_claude_and_other_vendors() {
        let models = crate::pricing::snapshot_models("bedrock", listable);
        assert!(models.iter().any(|m| is_claude(&m.id)), "no Claude");
        assert!(models.iter().any(|m| !is_claude(&m.id)), "no other vendors");
        assert!(models.iter().all(|m| m.price.is_some()));
    }

    /// Claude goes to the Messages route with `x-api-key`; other models to
    /// chat completions with a bearer token.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_family_goes_to_its_route_with_its_header() {
        use futures::StreamExt;
        let cases = [
            (
                "us.anthropic.claude-sonnet-5-5",
                "POST /anthropic/v1/messages HTTP/1.1",
                "x-api-key: br-key",
                concat!(
                    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m\",\"usage\":{\"input_tokens\":1,\"output_tokens\":0}}}\n\n",
                    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n",
                    "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
                    "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
                    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
                ),
            ),
            (
                "deepseek.v3.2",
                "POST /openai/v1/chat/completions HTTP/1.1",
                "authorization: bearer br-key",
                concat!(
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\n",
                    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n",
                ),
            ),
        ];
        for (model, path, header, reply) in cases {
            let (port, server) = crate::adapters::test_server::serve_once(reply);
            let ctx = AdapterContext {
                api_key: Some("br-key".into()),
                base_url: Some(format!("http://127.0.0.1:{port}")),
                http: crate::transport::HttpClient::default(),
                local_only: false,
            };
            let request = crate::adapters::test_server::user_request(model);
            let events: Vec<ProviderEvent> = BedrockAdapter::new()
                .stream_chat(request, ctx, CancellationToken::new())
                .await
                .unwrap()
                .collect()
                .await;
            let seen = server.join().unwrap();
            assert_eq!(seen.lines().next().unwrap(), path, "{model}");
            assert!(
                seen.to_ascii_lowercase()
                    .contains(&format!("\r\n{header}\r\n")),
                "{model}: {seen}"
            );
            assert!(seen.contains(&format!("\"model\":\"{model}\"")), "{seen}");
            let text: String = events
                .iter()
                .filter_map(|e| match e {
                    ProviderEvent::ContentDelta { content, .. } => Some(content.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(text, "Hi", "{model}: {events:?}");
        }
    }
}
