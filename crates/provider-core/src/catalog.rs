//! Provider catalog — metadata for settings UI, credential gates, and onboarding.
//! Every adapter registered in `adapter::registry()` must have a descriptor here.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialMode {
    /// No API key (e.g. local Ollama).
    None,
    /// Key optional — local OpenAI-compatible servers often accept any bearer token.
    Optional,
    /// Key required for chat streams.
    Required,
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderDescriptor {
    pub id: &'static str,
    pub display_name: &'static str,
    pub default_base_url: Option<&'static str>,
    pub credential_mode: CredentialMode,
    pub is_local: bool,
    pub show_base_url_field: bool,
    /// Adoption-priority tier:
    /// 0 = ship first (Anthropic, OpenAI, Ollama, OpenRouter, Zen, compat),
    /// 1 = add next (Gemini, Groq, LM Studio, DeepSeek, Mistral),
    /// 2 = Tier A expansion presets (xAI, Z.ai, …), 3 reserved.
    pub tier: u8,
    pub description: Option<&'static str>,
}

pub const PROVIDER_DESCRIPTORS: &[ProviderDescriptor] = &[
    ProviderDescriptor {
        id: "anthropic",
        display_name: "Anthropic",
        default_base_url: None,
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 0,
        description: None,
    },
    ProviderDescriptor {
        id: "openai",
        display_name: "OpenAI",
        default_base_url: None,
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 0,
        description: None,
    },
    ProviderDescriptor {
        id: "gemini",
        display_name: "Google Gemini",
        default_base_url: None,
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: false,
        tier: 1,
        description: None,
    },
    ProviderDescriptor {
        id: "openrouter",
        display_name: "OpenRouter",
        default_base_url: Some("https://openrouter.ai/api/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: false,
        tier: 0,
        description: Some("One API key, many models"),
    },
    ProviderDescriptor {
        id: "opencode_zen",
        display_name: "OpenCode Zen",
        default_base_url: Some("https://opencode.ai/zen/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: false,
        tier: 0,
        description: Some("Curated coding models — Claude, GPT, Gemini, and chat-compat"),
    },
    ProviderDescriptor {
        id: "ollama",
        display_name: "Ollama",
        default_base_url: Some("http://127.0.0.1:11434"),
        credential_mode: CredentialMode::None,
        is_local: true,
        show_base_url_field: true,
        tier: 0,
        description: None,
    },
    ProviderDescriptor {
        id: "lmstudio",
        display_name: "LM Studio",
        default_base_url: Some("http://localhost:1234/v1"),
        credential_mode: CredentialMode::Optional,
        is_local: true,
        show_base_url_field: true,
        tier: 1,
        description: None,
    },
    ProviderDescriptor {
        id: "groq",
        display_name: "Groq",
        default_base_url: Some("https://api.groq.com/openai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: false,
        tier: 1,
        description: None,
    },
    ProviderDescriptor {
        id: "deepseek",
        display_name: "DeepSeek",
        default_base_url: Some("https://api.deepseek.com"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: false,
        tier: 1,
        description: Some("Cost-efficient V4 models"),
    },
    ProviderDescriptor {
        id: "mistral",
        display_name: "Mistral",
        default_base_url: Some("https://api.mistral.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: false,
        tier: 1,
        description: Some("Codestral and Mistral Large"),
    },
    ProviderDescriptor {
        id: "openai_compat",
        display_name: "OpenAI Compatible",
        default_base_url: Some("http://localhost:8080/v1"),
        credential_mode: CredentialMode::Optional,
        is_local: true,
        show_base_url_field: true,
        tier: 0,
        description: Some("Custom endpoint (vLLM, LiteLLM, etc.)"),
    },
    // Tier A expansion (docs/plans/provider-expansion.md). Every entry below is
    // an `OpenAiPresetAdapter`; ids are keychain keys and are never renamed (D1).
    ProviderDescriptor {
        id: "xai",
        display_name: "xAI",
        default_base_url: Some("https://api.x.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Grok models"),
    },
    ProviderDescriptor {
        id: "zai",
        display_name: "Z.ai",
        default_base_url: Some("https://api.z.ai/api/paas/v4"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("GLM models"),
    },
    ProviderDescriptor {
        id: "moonshot",
        display_name: "Moonshot AI",
        default_base_url: Some("https://api.moonshot.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Kimi models"),
    },
    ProviderDescriptor {
        id: "qwen",
        display_name: "Qwen",
        default_base_url: Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Alibaba Model Studio — international endpoint"),
    },
    ProviderDescriptor {
        id: "together",
        display_name: "Together AI",
        default_base_url: Some("https://api.together.xyz/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "fireworks",
        display_name: "Fireworks AI",
        default_base_url: Some("https://api.fireworks.ai/inference/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "cerebras",
        display_name: "Cerebras",
        default_base_url: Some("https://api.cerebras.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Fast open-weight models"),
    },
    ProviderDescriptor {
        id: "sambanova",
        display_name: "SambaNova",
        default_base_url: Some("https://api.sambanova.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Fast open-weight models"),
    },
    ProviderDescriptor {
        id: "deepinfra",
        display_name: "DeepInfra",
        default_base_url: Some("https://api.deepinfra.com/v1/openai"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "novita",
        display_name: "Novita AI",
        default_base_url: Some("https://api.novita.ai/openai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "minimax",
        display_name: "MiniMax",
        default_base_url: Some("https://api.minimax.io/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("MiniMax models"),
    },
    ProviderDescriptor {
        id: "nvidia",
        display_name: "NVIDIA NIM",
        default_base_url: Some("https://integrate.api.nvidia.com/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Hosted open models"),
    },
    ProviderDescriptor {
        id: "perplexity",
        display_name: "Perplexity",
        default_base_url: Some("https://api.perplexity.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Agent API models"),
    },
    ProviderDescriptor {
        id: "huggingface",
        display_name: "Hugging Face",
        default_base_url: Some("https://router.huggingface.co/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Inference Providers router"),
    },
    ProviderDescriptor {
        id: "vercel",
        display_name: "Vercel AI Gateway",
        default_base_url: Some("https://ai-gateway.vercel.sh/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("One API key, many models"),
    },
    ProviderDescriptor {
        id: "ollama_cloud",
        display_name: "Ollama Cloud",
        default_base_url: Some("https://ollama.com/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Hosted Ollama models"),
    },
    ProviderDescriptor {
        id: "nebius",
        display_name: "Nebius",
        default_base_url: Some("https://api.tokenfactory.nebius.com/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "chutes",
        display_name: "Chutes",
        default_base_url: Some("https://llm.chutes.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "siliconflow",
        display_name: "SiliconFlow",
        default_base_url: Some("https://api.siliconflow.com/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "aimlapi",
        display_name: "AI/ML API",
        default_base_url: Some("https://api.aimlapi.com/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("One key for models from many vendors"),
    },
    ProviderDescriptor {
        id: "venice",
        display_name: "Venice AI",
        default_base_url: Some("https://api.venice.ai/api/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Private model hosting"),
    },
    ProviderDescriptor {
        id: "cohere",
        display_name: "Cohere",
        default_base_url: Some("https://api.cohere.ai/compatibility/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Command models"),
    },
    ProviderDescriptor {
        id: "baseten",
        display_name: "Baseten",
        default_base_url: Some("https://inference.baseten.co/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Fast open-weight models"),
    },
    ProviderDescriptor {
        id: "requesty",
        display_name: "Requesty",
        default_base_url: Some("https://router.requesty.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("One API key, many models"),
    },
    ProviderDescriptor {
        id: "featherless",
        display_name: "Featherless",
        default_base_url: Some("https://api.featherless.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "hyperbolic",
        display_name: "Hyperbolic",
        default_base_url: Some("https://api.hyperbolic.ai/inference/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight model catalog"),
    },
    ProviderDescriptor {
        id: "scaleway",
        display_name: "Scaleway",
        default_base_url: Some("https://api.scaleway.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight models hosted in Europe"),
    },
    ProviderDescriptor {
        id: "ovhcloud",
        display_name: "OVHcloud AI Endpoints",
        default_base_url: Some("https://oai.endpoints.kepler.ai.cloud.ovh.net/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight models hosted in Europe"),
    },
    ProviderDescriptor {
        id: "hetzner",
        display_name: "Hetzner",
        default_base_url: Some("https://inference.hetzner.com/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Open-weight models hosted in Europe"),
    },
    ProviderDescriptor {
        id: "stepfun",
        display_name: "StepFun",
        default_base_url: Some("https://api.stepfun.ai/v1"),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some("Step models"),
    },
    ProviderDescriptor {
        id: "azure",
        display_name: "Azure OpenAI",
        // Every resource has its own host; the user pastes theirs.
        default_base_url: None,
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some(
            "Your Azure deployments: enter your endpoint, then type a deployment name as the model",
        ),
    },
    ProviderDescriptor {
        id: "bedrock",
        display_name: "Amazon Bedrock",
        default_base_url: Some(crate::adapters::bedrock::BEDROCK_DEFAULT_ENDPOINT),
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some(
            "Claude and open models with a Bedrock API key; set your AWS region as the base URL",
        ),
    },
    ProviderDescriptor {
        id: "vertex",
        display_name: "Google Vertex AI",
        // The location (default global); the project comes from the key file.
        default_base_url: None,
        credential_mode: CredentialMode::Required,
        is_local: false,
        show_base_url_field: true,
        tier: 2,
        description: Some(
            "Gemini, Claude and open models; paste a service-account key file (JSON) as the key",
        ),
    },
    ProviderDescriptor {
        id: "llamacpp",
        display_name: "llama.cpp",
        default_base_url: Some("http://localhost:8080/v1"),
        credential_mode: CredentialMode::Optional,
        is_local: true,
        show_base_url_field: true,
        tier: 2,
        description: None,
    },
    ProviderDescriptor {
        id: "vllm",
        display_name: "vLLM",
        default_base_url: Some("http://localhost:8000/v1"),
        credential_mode: CredentialMode::Optional,
        is_local: true,
        show_base_url_field: true,
        tier: 2,
        description: None,
    },
    ProviderDescriptor {
        id: "jan",
        display_name: "Jan",
        default_base_url: Some("http://localhost:1337/v1"),
        credential_mode: CredentialMode::Optional,
        is_local: true,
        show_base_url_field: true,
        tier: 2,
        description: None,
    },
];

pub fn list_descriptors() -> &'static [ProviderDescriptor] {
    PROVIDER_DESCRIPTORS
}

pub fn descriptor(id: &str) -> Option<&'static ProviderDescriptor> {
    PROVIDER_DESCRIPTORS.iter().find(|d| d.id == id)
}

/// Returns true when onboarding / BYOK gate is satisfied for the active provider
/// or any stored cloud credential exists.
pub fn has_usable_provider_credential(
    active_provider: &str,
    has_keychain_secret: impl Fn(&str) -> bool,
) -> bool {
    if let Some(desc) = descriptor(active_provider) {
        if matches!(
            desc.credential_mode,
            CredentialMode::None | CredentialMode::Optional
        ) {
            return true;
        }
    }

    PROVIDER_DESCRIPTORS
        .iter()
        .filter(|d| d.credential_mode == CredentialMode::Required)
        .any(|d| has_keychain_secret(d.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registry_adapter_has_descriptor() {
        for adapter in crate::adapter::registry() {
            assert!(
                descriptor(adapter.id()).is_some(),
                "missing catalog descriptor for adapter {}",
                adapter.id()
            );
        }
    }

    #[test]
    fn every_descriptor_has_registry_adapter() {
        for desc in PROVIDER_DESCRIPTORS {
            let found = crate::adapter::registry()
                .iter()
                .any(|adapter| adapter.id() == desc.id);
            assert!(
                found,
                "catalog descriptor {} has no registered adapter",
                desc.id
            );
        }
    }

    #[test]
    fn credential_gate_ollama_active_without_key() {
        assert!(has_usable_provider_credential("ollama", |_| false));
    }

    #[test]
    fn credential_gate_openai_requires_stored_key_when_active() {
        assert!(!has_usable_provider_credential("openai", |_| false));
        assert!(has_usable_provider_credential("openai", |id| id == "openai"));
    }

    #[test]
    fn credential_gate_any_stored_cloud_key() {
        assert!(has_usable_provider_credential("anthropic", |id| id == "openrouter"));
    }
}
