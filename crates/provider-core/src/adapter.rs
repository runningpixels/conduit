use crate::schema::{
    EmbeddingRequest, EmbeddingResult, ImageGenerationRequest, ImageGenerationResult,
    ProviderError, ProviderEvent, ProviderRequest,
};
use async_trait::async_trait;
use futures::stream::Stream;
use std::pin::Pin;
use tokio_util::sync::CancellationToken;

pub use crate::schema::{ModelInfo, ProviderUsage};

#[derive(Debug, Clone)]
pub struct AdapterContext {
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    /// Shared HTTP client with connection pooling + timeouts (H3/H5).
    pub http: crate::transport::HttpClient,
    /// Phase 7 / M-WebSearch: whether `AppSettings.local_only` is on. Adapters
    /// must refuse to send hosted-search tools (and any other network-bearing
    /// hosted tool) when this is `true`. The desktop shell layers a
    /// provider-level check on top of this in `stream_manager.rs`.
    pub local_only: bool,
}

#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    /// Whether this adapter targets a locally-served endpoint (no cloud egress).
    /// Honored by `local_only` mode in the desktop shell to block cloud providers.
    /// Defaults to `false`; local servers (ollama, the openai_compat variant)
    /// override to `true`.
    fn is_local(&self) -> bool {
        false
    }
    async fn validate_credentials(&self, ctx: &AdapterContext) -> Result<(), ProviderError>;
    async fn list_models(&self, ctx: &AdapterContext) -> Result<Vec<ModelInfo>, ProviderError>;
    async fn stream_chat(
        &self,
        request: ProviderRequest,
        ctx: AdapterContext,
        cancel: CancellationToken,
    ) -> Result<Pin<Box<dyn Stream<Item = ProviderEvent> + Send>>, ProviderError>;

    /// t0-8: a single non-streaming image-generation call. Defaults to a
    /// clear "unsupported" error so every existing adapter keeps compiling
    /// and behaving exactly as before — only `openai` and `gemini` override
    /// it (M2); every other provider inherits this default and fails the
    /// call rather than silently doing nothing.
    async fn generate_image(
        &self,
        _request: ImageGenerationRequest,
        _ctx: &AdapterContext,
    ) -> Result<ImageGenerationResult, ProviderError> {
        Err(crate::error::fatal(format!(
            "{} does not support image generation",
            self.id()
        )))
    }

    /// t1-6 M1: a single non-streaming batch embedding call. Defaults to a
    /// clear "unsupported" error — same shape as `generate_image` — so every
    /// existing adapter keeps compiling and behaving exactly as before; only
    /// `openai`, `gemini`, `ollama` and the `openrouter` preset override it
    /// (M1/M2). Every other provider inherits this default and fails the
    /// call rather than silently doing nothing.
    async fn generate_embeddings(
        &self,
        _request: EmbeddingRequest,
        _ctx: &AdapterContext,
    ) -> Result<EmbeddingResult, ProviderError> {
        Err(crate::error::fatal(format!(
            "{} does not support embeddings",
            self.id()
        )))
    }

    /// Dictation: one recording in, its text out. Defaults to "unsupported";
    /// `openai` and the `openrouter` and `groq` presets override it (see
    /// `transcription::TRANSCRIPTION_PROVIDERS`).
    async fn transcribe_audio(
        &self,
        _request: crate::transcription::TranscriptionRequest,
        _ctx: &AdapterContext,
    ) -> Result<String, ProviderError> {
        Err(crate::error::fatal(format!(
            "{} does not support transcription",
            self.id()
        )))
    }
}

pub fn registry() -> Vec<Box<dyn ProviderAdapter>> {
    vec![
        Box::new(crate::adapters::anthropic::AnthropicAdapter),
        Box::new(crate::adapters::openai::OpenAiAdapter::official()),
        Box::new(crate::adapters::gemini::GeminiAdapter),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::openrouter()),
        Box::new(crate::adapters::opencode_zen::OpenCodeZenAdapter::new()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::groq()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::deepseek()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::mistral()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::lmstudio()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::xai()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::zai()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::moonshot()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::qwen()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::together()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::fireworks()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::cerebras()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::sambanova()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::deepinfra()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::novita()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::minimax()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::nvidia()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::perplexity()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::huggingface()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::vercel()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::ollama_cloud()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::nebius()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::chutes()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::siliconflow()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::aimlapi()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::venice()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::cohere()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::baseten()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::requesty()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::featherless()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::hyperbolic()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::scaleway()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::ovhcloud()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::hetzner()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::stepfun()),
        Box::new(crate::adapters::azure::AzureOpenAiAdapter::new()),
        Box::new(crate::adapters::bedrock::BedrockAdapter::new()),
        Box::new(crate::adapters::vertex::VertexAdapter::new()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::llamacpp()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::vllm()),
        Box::new(crate::adapters::openai_preset::OpenAiPresetAdapter::jan()),
        Box::new(crate::adapters::openai_compat::OpenAiCompatAdapter::default()),
        Box::new(crate::adapters::ollama::OllamaAdapter),
    ]
}

pub fn get_adapter(id: &str) -> Option<Box<dyn ProviderAdapter>> {
    registry().into_iter().find(|a| a.id() == id)
}

pub trait StreamParser: Send {
    fn parse_chunk(
        &mut self,
        request_id: &str,
        data: &str,
        index: &mut usize,
    ) -> Vec<ProviderEvent>;

    /// The `finish_reason` for the stream's closing `MessageComplete`, when the
    /// parser saw a stop reason worth reporting (see
    /// [`crate::output_limits::FINISH_REASON_LENGTH`]). `None` reports `"stop"`.
    fn finish_reason(&self) -> Option<&str> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_only_classification_matches_provider_kind() {
        // M4: only locally-served adapters report is_local(). The desktop shell's
        // local_only gate relies on this to distinguish cloud from local providers.
        let registry = registry();
        let local_ids: Vec<&str> = registry
            .iter()
            .filter(|a| a.is_local())
            .map(|a| a.id())
            .collect();
        let cloud_ids: Vec<&str> = registry
            .iter()
            .filter(|a| !a.is_local())
            .map(|a| a.id())
            .collect();

        assert!(
            local_ids.contains(&"ollama"),
            "ollama must be local: {local_ids:?}"
        );
        assert!(
            local_ids.contains(&"openai_compat"),
            "openai_compat must be local: {local_ids:?}"
        );
        assert!(
            local_ids.contains(&"lmstudio"),
            "lmstudio must be local: {local_ids:?}"
        );
        assert!(
            cloud_ids.contains(&"gemini"),
            "gemini must be cloud: {cloud_ids:?}"
        );
        assert!(
            cloud_ids.contains(&"openrouter"),
            "openrouter must be cloud: {cloud_ids:?}"
        );
        assert!(
            cloud_ids.contains(&"deepseek"),
            "deepseek must be cloud: {cloud_ids:?}"
        );
        assert!(
            cloud_ids.contains(&"mistral"),
            "mistral must be cloud: {cloud_ids:?}"
        );
        assert!(
            cloud_ids.contains(&"opencode_zen"),
            "opencode_zen must be cloud: {cloud_ids:?}"
        );
        assert!(
            cloud_ids.contains(&"anthropic"),
            "anthropic must be cloud: {cloud_ids:?}"
        );
        assert!(
            cloud_ids.contains(&"openai"),
            "openai must be cloud: {cloud_ids:?}"
        );
    }

    /// The renderer keeps a copy of this set (`FALLBACK_LOCAL_PROVIDER_IDS` in
    /// `apps/desktop/src/workspace/settings/ProviderPicker.tsx`) so a provider
    /// switch can tell whether it leaves local-only mode before the descriptor
    /// list has loaded. Adding a local adapter means updating both.
    #[test]
    fn local_adapter_ids_match_the_renderer_fallback() {
        let mut local_ids: Vec<&str> = registry()
            .iter()
            .filter(|a| a.is_local())
            .map(|a| a.id())
            .collect();
        local_ids.sort_unstable();
        assert_eq!(
            local_ids,
            [
                "jan",
                "llamacpp",
                "lmstudio",
                "ollama",
                "openai_compat",
                "vllm"
            ]
        );
    }
}
