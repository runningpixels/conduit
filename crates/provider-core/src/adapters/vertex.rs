//! Google Vertex AI with a service-account key (or gcloud's application
//! default credentials file), pasted into the key field.
//!
//! Vertex needs a Google OAuth access token, valid for an hour. The pasted
//! JSON is exchanged for one at Google's token endpoint ([`access_token`]):
//! - `"type": "service_account"`: an RS256-signed JWT (signed with `ring`)
//!   traded for a token, the standard server-to-server flow;
//! - `"type": "authorized_user"` (gcloud's `application_default_credentials.json`):
//!   its refresh token traded for one.
//!
//! Tokens are cached in memory until five minutes before they expire.
//!
//! Routing, on `https://{location}-aiplatform.googleapis.com` (or
//! `aiplatform.googleapis.com` for `global`):
//! - Claude: Anthropic's Messages body at
//!   `…/publishers/anthropic/models/{model}:streamRawPredict`, without
//!   `model` and with `anthropic_version: vertex-2023-10-16`;
//! - Gemini and the open models (Llama, DeepSeek, Qwen, gpt-oss, Grok…): the
//!   OpenAI-compatible `…/endpoints/openapi/chat/completions`, with Gemini ids
//!   prefixed `google/`.
//!
//! Vertex has no model listing; the list comes from the bundled models.dev
//! snapshot. The settings "Base URL" field holds the location (default
//! `global`).

use crate::adapter::{AdapterContext, ModelInfo, ProviderAdapter};
use crate::adapters::openai::OpenAiAdapter;
use crate::error::fatal;
use crate::schema::{ProviderError, ProviderEvent, ProviderRequest};
use async_trait::async_trait;
use base64::Engine;
use futures::stream::Stream;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

const BAD_KEY: &str = "Paste the contents of your Google Cloud service-account key file (JSON) as the key, or gcloud's application_default_credentials.json.";
const NO_PROJECT: &str = "The pasted credentials name no Google Cloud project. Use a service-account key file, or run `gcloud auth application-default set-quota-project <project>` first.";

pub struct VertexAdapter {
    openai: OpenAiAdapter,
}

impl VertexAdapter {
    pub fn new() -> Self {
        Self {
            openai: OpenAiAdapter::preset(
                "vertex",
                "Google Vertex AI",
                "https://aiplatform.googleapis.com",
                false,
                false,
                &[],
                true,
                false,
            ),
        }
    }
}

impl Default for VertexAdapter {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize)]
struct Credentials {
    #[serde(rename = "type")]
    kind: Option<String>,
    project_id: Option<String>,
    quota_project_id: Option<String>,
    client_email: Option<String>,
    private_key: Option<String>,
    token_uri: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
    refresh_token: Option<String>,
}

impl Credentials {
    fn parse(raw: Option<&str>) -> Result<Self, ProviderError> {
        let raw = raw.map(str::trim).unwrap_or_default();
        if raw.is_empty() {
            return Err(crate::adapters::missing_key());
        }
        let creds: Self = serde_json::from_str(raw).map_err(|_| fatal(BAD_KEY))?;
        match creds.kind.as_deref() {
            Some("service_account")
                if creds.client_email.is_some() && creds.private_key.is_some() =>
            {
                Ok(creds)
            }
            Some("authorized_user")
                if creds.client_id.is_some()
                    && creds.client_secret.is_some()
                    && creds.refresh_token.is_some() =>
            {
                Ok(creds)
            }
            _ => Err(fatal(BAD_KEY)),
        }
    }

    fn project(&self) -> Result<&str, ProviderError> {
        self.project_id
            .as_deref()
            .or(self.quota_project_id.as_deref())
            .filter(|p| !p.trim().is_empty())
            .ok_or_else(|| fatal(NO_PROJECT))
    }

    fn token_url(&self) -> &str {
        self.token_uri.as_deref().unwrap_or(GOOGLE_TOKEN_URL)
    }
}

/// Where requests go: the API host and the location in the resource path.
#[derive(Debug, PartialEq)]
pub struct Endpoint {
    pub host: String,
    pub location: String,
}

/// The settings value (empty, a location such as `us-central1`, or a URL on
/// an `aiplatform.googleapis.com` host) as host + location. Any other URL is
/// kept as the host, with location `global` (a proxy or a test server).
pub fn endpoint(raw: Option<&str>) -> Endpoint {
    let value = raw.map(str::trim).unwrap_or_default().trim_end_matches('/');
    let for_location = |location: &str| Endpoint {
        host: if location == "global" {
            "https://aiplatform.googleapis.com".to_string()
        } else {
            format!("https://{location}-aiplatform.googleapis.com")
        },
        location: location.to_string(),
    };
    if value.is_empty() {
        return for_location("global");
    }
    if !value.contains("://") {
        return for_location(value);
    }
    let Ok(parsed) = url::Url::parse(value) else {
        return for_location("global");
    };
    let host = parsed.host_str().unwrap_or_default();
    if host == "aiplatform.googleapis.com" {
        return for_location("global");
    }
    if let Some(location) = host.strip_suffix("-aiplatform.googleapis.com") {
        return for_location(location);
    }
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Endpoint {
        host: format!("{}://{host}{port}", parsed.scheme()),
        location: "global".to_string(),
    }
}

fn token_cache() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<String, (String, Instant)>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A Google access token for the pasted credentials, from the cache while it
/// has more than five minutes left.
async fn access_token(ctx: &AdapterContext, creds: &Credentials) -> Result<String, ProviderError> {
    let cache_key = creds
        .client_email
        .clone()
        .or_else(|| creds.refresh_token.clone())
        .unwrap_or_default();
    if let Ok(cache) = token_cache().lock() {
        if let Some((token, expires)) = cache.get(&cache_key) {
            if *expires > Instant::now() + Duration::from_secs(300) {
                return Ok(token.clone());
            }
        }
    }
    let form = token_request_form(creds)?;
    let reply = crate::transport::post_form(&ctx.http, creds.token_url(), form).await?;
    let token = reply
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| fatal("Google's token endpoint returned no access token."))?
        .to_string();
    let lifetime = reply
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(3600);
    if let Ok(mut cache) = token_cache().lock() {
        cache.insert(
            cache_key,
            (
                token.clone(),
                Instant::now() + Duration::from_secs(lifetime),
            ),
        );
    }
    Ok(token)
}

fn token_request_form(creds: &Credentials) -> Result<String, ProviderError> {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    if creds.kind.as_deref() == Some("authorized_user") {
        form.append_pair("grant_type", "refresh_token")
            .append_pair("client_id", creds.client_id.as_deref().unwrap_or_default())
            .append_pair(
                "client_secret",
                creds.client_secret.as_deref().unwrap_or_default(),
            )
            .append_pair(
                "refresh_token",
                creds.refresh_token.as_deref().unwrap_or_default(),
            );
    } else {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let assertion = signed_jwt(creds, now)?;
        form.append_pair("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer")
            .append_pair("assertion", &assertion);
    }
    Ok(form.finish())
}

/// The service account's token request: header and claims, base64url-encoded
/// and signed RS256 with the account's private key.
fn signed_jwt(creds: &Credentials, now: u64) -> Result<String, ProviderError> {
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = b64.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = json!({
        "iss": creds.client_email,
        "scope": SCOPE,
        "aud": creds.token_url(),
        "iat": now,
        "exp": now + 3600,
    });
    let claims = b64.encode(claims.to_string());
    let message = format!("{header}.{claims}");
    let der = pem_to_der(creds.private_key.as_deref().unwrap_or_default())?;
    let key = ring::signature::RsaKeyPair::from_pkcs8(&der)
        .map_err(|_| fatal("The service-account private key could not be read."))?;
    let mut signature = vec![0; key.public().modulus_len()];
    key.sign(
        &ring::signature::RSA_PKCS1_SHA256,
        &ring::rand::SystemRandom::new(),
        message.as_bytes(),
        &mut signature,
    )
    .map_err(|_| fatal("Signing the Google token request failed."))?;
    Ok(format!("{message}.{}", b64.encode(signature)))
}

fn pem_to_der(pem: &str) -> Result<Vec<u8>, ProviderError> {
    let body: String = pem
        .replace("\\n", "\n")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("-----"))
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(body)
        .map_err(|_| fatal("The service-account private key could not be read."))
}

fn is_claude(model_id: &str) -> bool {
    model_id.starts_with("claude")
}

/// Bundled models this adapter can reach: Claude, Gemini chat models and the
/// open models on the OpenAI-compatible endpoint. Embedding, speech and
/// image models, and Mistral (served only through its own `rawPredict`
/// route), are left out.
pub fn listable(model_id: &str) -> bool {
    let id = model_id.to_ascii_lowercase();
    ![
        "embedding",
        "tts",
        "image",
        "nano-banana",
        "mistral",
        "codestral",
    ]
    .iter()
    .any(|m| id.contains(m))
}

/// The id the OpenAI-compatible endpoint expects: Gemini ids carry a
/// `google/` publisher prefix; open models already name theirs.
fn openai_model_id(model_id: &str) -> String {
    if model_id.contains('/') {
        model_id.to_string()
    } else {
        format!("google/{model_id}")
    }
}

#[async_trait]
impl ProviderAdapter for VertexAdapter {
    fn id(&self) -> &'static str {
        "vertex"
    }

    fn display_name(&self) -> &'static str {
        "Google Vertex AI"
    }

    /// Exchanges the pasted credentials for an access token: proves the key
    /// file and project without spending tokens.
    async fn validate_credentials(&self, ctx: &AdapterContext) -> Result<(), ProviderError> {
        let creds = Credentials::parse(ctx.api_key.as_deref())?;
        creds.project()?;
        access_token(ctx, &creds).await?;
        Ok(())
    }

    async fn list_models(&self, ctx: &AdapterContext) -> Result<Vec<ModelInfo>, ProviderError> {
        Credentials::parse(ctx.api_key.as_deref())?.project()?;
        Ok(crate::pricing::snapshot_models("vertex", listable))
    }

    async fn stream_chat(
        &self,
        mut request: ProviderRequest,
        ctx: AdapterContext,
        cancel: CancellationToken,
    ) -> Result<Pin<Box<dyn Stream<Item = ProviderEvent> + Send>>, ProviderError> {
        let creds = Credentials::parse(ctx.api_key.as_deref())?;
        let project = creds.project()?.to_string();
        let token = access_token(&ctx, &creds).await?;
        let Endpoint { host, location } = endpoint(ctx.base_url.as_deref());
        let resource = format!("{host}/v1/projects/{project}/locations/{location}");

        if is_claude(&request.model_id) {
            let model = request
                .model_id
                .strip_suffix("@default")
                .unwrap_or(&request.model_id)
                .to_string();
            let url = format!("{resource}/publishers/anthropic/models/{model}:streamRawPredict");
            let headers = crate::transport::bearer_header(&token)?;
            crate::adapters::anthropic::stream_messages_to(
                request,
                &ctx,
                cancel,
                &host,
                url,
                headers,
                |body| {
                    if let Some(map) = body.as_object_mut() {
                        map.remove("model");
                        map.insert("anthropic_version".into(), json!("vertex-2023-10-16"));
                    }
                },
            )
            .await
        } else {
            request.model_id = openai_model_id(&request.model_id);
            let mut ctx = ctx.clone();
            ctx.api_key = Some(token);
            ctx.base_url = Some(format!("{resource}/endpoints/openapi"));
            self.openai.stream_chat(request, ctx, cancel).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    /// A throwaway 2048-bit RSA key (PKCS#8), generated for these tests only.
    const TEST_KEY: &str = include_str!("vertex_test_key.pem");

    fn service_account(token_uri: &str) -> String {
        json!({
            "type": "service_account",
            "project_id": "proj-1",
            "client_email": "conduit@proj-1.iam.gserviceaccount.com",
            "private_key": TEST_KEY,
            "token_uri": token_uri,
        })
        .to_string()
    }

    #[test]
    fn location_settings_become_host_and_location() {
        assert_eq!(
            endpoint(None),
            Endpoint {
                host: "https://aiplatform.googleapis.com".into(),
                location: "global".into()
            }
        );
        assert_eq!(
            endpoint(Some("us-central1")),
            Endpoint {
                host: "https://us-central1-aiplatform.googleapis.com".into(),
                location: "us-central1".into()
            }
        );
        assert_eq!(
            endpoint(Some("https://europe-west4-aiplatform.googleapis.com/v1/")),
            Endpoint {
                host: "https://europe-west4-aiplatform.googleapis.com".into(),
                location: "europe-west4".into()
            }
        );
        assert_eq!(
            endpoint(Some("https://aiplatform.googleapis.com")).location,
            "global"
        );
    }

    #[test]
    fn credentials_must_be_a_key_file() {
        assert!(Credentials::parse(Some("sk-not-json")).is_err());
        assert!(Credentials::parse(Some(r#"{"type":"service_account"}"#)).is_err());
        let adc =
            r#"{"type":"authorized_user","client_id":"a","client_secret":"b","refresh_token":"c"}"#;
        let creds = Credentials::parse(Some(adc)).unwrap();
        assert_eq!(creds.project().unwrap_err().message, NO_PROJECT);
        let sa = Credentials::parse(Some(&service_account(GOOGLE_TOKEN_URL))).unwrap();
        assert_eq!(sa.project().unwrap(), "proj-1");
    }

    #[test]
    fn jwt_is_signed_rs256_with_the_account_claims() {
        let creds = Credentials::parse(Some(&service_account(GOOGLE_TOKEN_URL))).unwrap();
        let jwt = signed_jwt(&creds, 1_000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let claims: Value = serde_json::from_slice(&b64.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["iss"], "conduit@proj-1.iam.gserviceaccount.com");
        assert_eq!(claims["aud"], GOOGLE_TOKEN_URL);
        assert_eq!(claims["exp"], 4_600);
        assert_eq!(claims["scope"], SCOPE);
        // Verify the signature with the key's public half.
        let der = pem_to_der(TEST_KEY).unwrap();
        let pair = ring::signature::RsaKeyPair::from_pkcs8(&der).unwrap();
        let public = ring::signature::UnparsedPublicKey::new(
            &ring::signature::RSA_PKCS1_2048_8192_SHA256,
            pair.public().as_ref(),
        );
        let signature = b64.decode(parts[2]).unwrap();
        public
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
            .unwrap();
    }

    #[test]
    fn model_ids_route_and_list() {
        assert_eq!(
            openai_model_id("gemini-3.5-flash"),
            "google/gemini-3.5-flash"
        );
        assert_eq!(
            openai_model_id("meta/llama-4-scout-17b-16e-instruct-maas"),
            "meta/llama-4-scout-17b-16e-instruct-maas"
        );
        assert!(is_claude("claude-sonnet-5-5@default"));
        for id in [
            "gemini-3.5-flash",
            "claude-opus-5@default",
            "deepseek-ai/deepseek-v4.1-flash-maas",
            "xai/grok-4.6",
        ] {
            assert!(listable(id), "{id}");
        }
        for id in [
            "gemini-embedding-001",
            "gemini-2.5-flash-tts",
            "gemini-3-pro-image",
            "mistral-medium-3",
            "codestral-2",
        ] {
            assert!(!listable(id), "{id}");
        }
        let models = crate::pricing::snapshot_models("vertex", listable);
        assert!(models.iter().any(|m| is_claude(&m.id)));
        assert!(models.iter().any(|m| m.id.starts_with("gemini")));
    }

    /// Token exchange, then each family to its route with the bearer token.
    #[tokio::test(flavor = "multi_thread")]
    async fn token_then_each_family_to_its_route() {
        let cases = [
            (
                "claude-sonnet-5-5@default",
                "POST /v1/projects/proj-1/locations/global/publishers/anthropic/models/claude-sonnet-5-5:streamRawPredict HTTP/1.1",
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
                "gemini-3.5-flash",
                "POST /v1/projects/proj-1/locations/global/endpoints/openapi/chat/completions HTTP/1.1",
                concat!(
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\n",
                    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n",
                ),
            ),
        ];
        for (i, (model, path, reply)) in cases.into_iter().enumerate() {
            let (token_port, token_server) = crate::adapters::test_server::serve_once_with(
                "application/json",
                r#"{"access_token":"ya29.test","expires_in":3600,"token_type":"Bearer"}"#,
            );
            let (api_port, api_server) = crate::adapters::test_server::serve_once(reply);
            // A distinct account per case so the token cache does not skip
            // the exchange this case serves.
            let key = service_account(&format!("http://127.0.0.1:{token_port}/token"))
                .replace("conduit@", &format!("conduit{i}@"));
            let ctx = AdapterContext {
                api_key: Some(key),
                base_url: Some(format!("http://127.0.0.1:{api_port}")),
                http: crate::transport::HttpClient::default(),
                local_only: false,
            };
            let request = crate::adapters::test_server::user_request(model);
            let events: Vec<ProviderEvent> = VertexAdapter::new()
                .stream_chat(request, ctx, CancellationToken::new())
                .await
                .unwrap()
                .collect()
                .await;

            let token_request = token_server.join().unwrap();
            assert!(
                token_request.starts_with("POST /token HTTP/1.1"),
                "{token_request}"
            );
            assert!(
                token_request.contains(
                    "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion="
                ),
                "{token_request}"
            );

            let seen = api_server.join().unwrap();
            assert_eq!(seen.lines().next().unwrap(), path, "{model}");
            assert!(
                seen.to_ascii_lowercase()
                    .contains("\r\nauthorization: bearer ya29.test\r\n"),
                "{seen}"
            );
            if is_claude(model) {
                assert!(
                    !seen.contains("\"model\""),
                    "Claude body names no model: {seen}"
                );
                assert!(
                    seen.contains("\"anthropic_version\":\"vertex-2023-10-16\""),
                    "{seen}"
                );
            } else {
                assert!(
                    seen.contains("\"model\":\"google/gemini-3.5-flash\""),
                    "{seen}"
                );
            }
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
