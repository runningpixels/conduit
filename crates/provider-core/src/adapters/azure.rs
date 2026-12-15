//! Azure OpenAI (and Azure AI Foundry) through the v1 API: an OpenAI-shaped
//! `/openai/v1/chat/completions` on the user's own resource, keyed with an
//! `api-key` header. The request body's `model` is the user's *deployment
//! name*, not a model id.
//!
//! The endpoint has no usable default (every resource has its own host), so a
//! request without one fails with a message saying where to set it. The
//! user may paste the resource URL in any of the forms the Azure portal shows;
//! [`normalize_endpoint`] turns it into the v1 base.
//!
//! `list_models` returns nothing on purpose: Azure's `/models` lists models
//! the resource *could* deploy, not its deployments, and picking one of those
//! fails. With an empty list the settings screen offers a text box, where the
//! user types their deployment name.

use crate::adapter::{AdapterContext, ModelInfo, ProviderAdapter};
use crate::adapters::openai::OpenAiAdapter;
use crate::error::fatal;
use crate::schema::{ProviderError, ProviderEvent, ProviderRequest};
use async_trait::async_trait;
use futures::stream::Stream;
use std::pin::Pin;
use tokio_util::sync::CancellationToken;

/// Shown as the base-URL placeholder; never contacted.
pub const AZURE_ENDPOINT_EXAMPLE: &str = "https://YOUR-RESOURCE.openai.azure.com/openai/v1";

const MISSING_ENDPOINT: &str =
    "Set your Azure endpoint (for example https://YOUR-RESOURCE.openai.azure.com) in Settings → Providers.";

pub struct AzureOpenAiAdapter(OpenAiAdapter);

impl AzureOpenAiAdapter {
    pub fn new() -> Self {
        let mut inner = OpenAiAdapter::preset(
            "azure",
            "Azure OpenAI",
            AZURE_ENDPOINT_EXAMPLE,
            false,
            false,
            &[],
            // Chat completions serves every deployment type (OpenAI models and
            // Foundry's DeepSeek, Llama, Grok…); the Responses API does not.
            true,
            false,
        );
        inner.api_key_header = Some("api-key");
        Self(inner)
    }

    /// The context with its base URL turned into the v1 base, or an error
    /// when the user has not set an endpoint yet.
    fn context(ctx: &AdapterContext) -> Result<AdapterContext, ProviderError> {
        let base = ctx
            .base_url
            .as_deref()
            .and_then(normalize_endpoint)
            .ok_or_else(|| fatal(MISSING_ENDPOINT))?;
        let mut ctx = ctx.clone();
        ctx.base_url = Some(base);
        Ok(ctx)
    }
}

impl Default for AzureOpenAiAdapter {
    fn default() -> Self {
        Self::new()
    }
}

/// `https://res.openai.azure.com`, `…/openai`, `…/openai/v1/` and the Foundry
/// forms (`https://res.services.ai.azure.com/…`, project URLs ending in
/// `/openai/v1`) all become `<host and path>/openai/v1`. `None` for an empty
/// value or the placeholder.
pub fn normalize_endpoint(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.contains("YOUR-RESOURCE") {
        return None;
    }
    // A pasted request URL: keep only the part before the API path.
    let base = match trimmed.find("/openai/") {
        Some(i) => &trimmed[..i],
        None => trimmed.strip_suffix("/openai").unwrap_or(trimmed),
    };
    let base = base.split('?').next().unwrap_or(base).trim_end_matches('/');
    Some(format!("{base}/openai/v1"))
}

#[async_trait]
impl ProviderAdapter for AzureOpenAiAdapter {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    fn display_name(&self) -> &'static str {
        self.0.display_name()
    }

    fn is_local(&self) -> bool {
        false
    }

    async fn validate_credentials(&self, ctx: &AdapterContext) -> Result<(), ProviderError> {
        self.0.validate_credentials(&Self::context(ctx)?).await
    }

    async fn list_models(&self, ctx: &AdapterContext) -> Result<Vec<ModelInfo>, ProviderError> {
        Self::context(ctx)?;
        Ok(Vec::new())
    }

    async fn stream_chat(
        &self,
        request: ProviderRequest,
        ctx: AdapterContext,
        cancel: CancellationToken,
    ) -> Result<Pin<Box<dyn Stream<Item = ProviderEvent> + Send>>, ProviderError> {
        let ctx = Self::context(&ctx)?;
        self.0.stream_chat(request, ctx, cancel).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_forms_become_the_v1_base() {
        let want = "https://res.openai.azure.com/openai/v1";
        for raw in [
            "https://res.openai.azure.com",
            "https://res.openai.azure.com/",
            " https://res.openai.azure.com/openai ",
            "https://res.openai.azure.com/openai/v1",
            "https://res.openai.azure.com/openai/v1/",
            "https://res.openai.azure.com/openai/v1/chat/completions",
            "https://res.openai.azure.com/openai/deployments/gpt/chat/completions?api-version=2024-10-21",
        ] {
            assert_eq!(normalize_endpoint(raw).as_deref(), Some(want), "{raw}");
        }
        assert_eq!(
            normalize_endpoint("https://res.services.ai.azure.com/api/projects/p1/openai/v1")
                .as_deref(),
            Some("https://res.services.ai.azure.com/api/projects/p1/openai/v1")
        );
        assert_eq!(
            normalize_endpoint("https://res.services.ai.azure.com").as_deref(),
            Some("https://res.services.ai.azure.com/openai/v1")
        );
    }

    #[test]
    fn missing_or_placeholder_endpoint_is_none() {
        assert_eq!(normalize_endpoint(""), None);
        assert_eq!(normalize_endpoint("   "), None);
        assert_eq!(normalize_endpoint(AZURE_ENDPOINT_EXAMPLE), None);
    }

    #[test]
    fn key_goes_in_the_api_key_header_not_authorization() {
        let adapter = AzureOpenAiAdapter::new();
        let ctx = AdapterContext {
            api_key: Some("secret".into()),
            base_url: Some("https://res.openai.azure.com".into()),
            http: crate::transport::HttpClient::default(),
            local_only: false,
        };
        let headers = adapter.0.request_headers(&ctx).unwrap();
        assert_eq!(headers.get("api-key").unwrap(), "secret");
        assert!(headers.get(reqwest::header::AUTHORIZATION).is_none());
    }

    #[tokio::test]
    async fn requests_without_an_endpoint_explain_where_to_set_it() {
        let adapter = AzureOpenAiAdapter::new();
        let ctx = AdapterContext {
            api_key: Some("secret".into()),
            base_url: None,
            http: crate::transport::HttpClient::default(),
            local_only: false,
        };
        let err = adapter.list_models(&ctx).await.unwrap_err();
        assert!(err.message.contains("Azure endpoint"), "{}", err.message);
        let ok = AdapterContext {
            base_url: Some("https://res.openai.azure.com".into()),
            ..ctx
        };
        assert!(adapter.list_models(&ok).await.unwrap().is_empty());
    }

    /// One request against a fake Azure resource: the path, the key header
    /// and the deployment name in the body, and the streamed reply (including
    /// Azure's leading `prompt_filter_results` chunk with no choices).
    #[tokio::test(flavor = "multi_thread")]
    async fn chat_goes_to_the_v1_path_with_the_deployment_name() {
        use futures::StreamExt;
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).unwrap();
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if raw.len() >= end + 4 + len || n == 0 {
                        break;
                    }
                }
            }
            let body = concat!(
                "data: {\"id\":\"\",\"model\":\"\",\"choices\":[],\"prompt_filter_results\":[{\"prompt_index\":0,\"content_filter_results\":{}}]}\n\n",
                "data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"content_filter_results\":{}}]}\n\n",
                "data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n",
            );
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&raw).to_string()
        });

        let adapter = AzureOpenAiAdapter::new();
        let ctx = AdapterContext {
            api_key: Some("secret".into()),
            base_url: Some(format!("http://127.0.0.1:{port}/")),
            http: crate::transport::HttpClient::default(),
            local_only: false,
        };
        let request = ProviderRequest {
            request_id: "req-az".into(),
            conversation_id: "conv-1".into(),
            model_id: "my-gpt-deployment".into(),
            messages: vec![crate::schema::Message {
                id: "m1".into(),
                conversation_id: "conv-1".into(),
                role: crate::schema::MessageRole::User,
                author_label: None,
                provider_message_id: None,
                request_id: None,
                interrupted_at: None,
                metadata: None,
                parts: vec![crate::schema::MessagePart {
                    id: "p1".into(),
                    message_id: "m1".into(),
                    index: 0,
                    kind: crate::schema::MessagePartKind::Text,
                    content: Some("hello".into()),
                    mime_type: None,
                    tool_call_id: None,
                    artifact_id: None,
                    attachment_id: None,
                    blob_ref: None,
                    metadata: None,
                    created_at: "now".into(),
                }],
                created_at: "now".into(),
            }],
            system_prompt: None,
            developer_prompt: None,
            attachments: None,
            tool_definitions: vec![],
            generation_controls: None,
            response_format: None,
            web_search: None,
            continue_message_id: None,
        };
        let stream = adapter
            .stream_chat(request, ctx, CancellationToken::new())
            .await
            .unwrap();
        let events: Vec<ProviderEvent> = stream.collect().await;
        let seen = server.join().unwrap();

        let first = seen.lines().next().unwrap();
        assert_eq!(first, "POST /openai/v1/chat/completions HTTP/1.1");
        let lower = seen.to_ascii_lowercase();
        assert!(lower.contains("\r\napi-key: secret\r\n"), "{seen}");
        assert!(!lower.contains("\r\nauthorization:"), "{seen}");
        assert!(seen.contains("\"model\":\"my-gpt-deployment\""), "{seen}");
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ContentDelta { content, .. } => Some(content.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Hi", "{events:?}");
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, ProviderEvent::Error { .. })),
            "{events:?}"
        );
    }
}
