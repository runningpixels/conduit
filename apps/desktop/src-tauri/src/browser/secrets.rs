// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Emilio Olivares

//! The person's saved API keys and sign-in passwords, which an agent is never
//! let type into a page (workflows and chat both check them before `type_text`).

use crate::state::AppState;

/// Provider ids whose saved keys are checked before an agent types text.
/// The keychain can't list what it holds, so these plus the active provider
/// and any with a custom endpoint are looked up.
pub const KEYED_PROVIDERS: &[&str] = &[
    "anthropic",
    "openai",
    "openrouter",
    "groq",
    "google",
    "gemini",
    "mistral",
    "deepseek",
    "xai",
    "together",
    "fireworks",
    "cohere",
    "perplexity",
    "cerebras",
    "moonshot",
    "zai",
];

/// The listed ids plus every built-in provider that takes a key, so a key
/// saved for any of them is refused, not only for the providers above.
fn keyed_provider_ids() -> Vec<String> {
    let mut ids: Vec<String> = KEYED_PROVIDERS.iter().map(|s| s.to_string()).collect();
    ids.extend(
        provider_core::catalog::list_descriptors()
            .iter()
            .filter(|d| d.credential_mode != provider_core::catalog::CredentialMode::None)
            .map(|d| d.id.to_string()),
    );
    ids
}

/// The person's saved API keys and saved sign-in passwords, to refuse typing
/// them into a page. Read from the keychain each time; never logged or sent.
pub fn saved_secrets(state: &AppState) -> Vec<String> {
    let mut ids = keyed_provider_ids();
    if let Ok(settings) = state.settings() {
        ids.push(settings.active_provider.clone());
        ids.extend(settings.provider_endpoints.keys().cloned());
    }
    ids.sort();
    ids.dedup();
    let store = state.credential_store();
    let mut secrets: Vec<String> = ids
        .iter()
        .filter_map(|id| store.get_secret(id).ok())
        .filter(|s| !s.trim().is_empty())
        .collect();
    secrets.extend(
        super::signins::logins(state)
            .into_iter()
            .map(|l| l.password),
    );
    secrets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_keyed_built_in_provider_is_checked() {
        let ids = keyed_provider_ids();
        for id in [
            "venice",
            "aimlapi",
            "deepinfra",
            "azure",
            "hetzner",
            "anthropic",
        ] {
            assert!(ids.iter().any(|i| i == id), "{id} missing");
        }
        assert!(!ids.iter().any(|i| i == "ollama"), "ollama takes no key");
    }
}
