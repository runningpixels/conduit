use crate::error::{fatal, from_http_status, retryable};
use crate::schema::ProviderError;
use bytes::Bytes;
use futures::stream::{Stream, StreamExt};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use std::pin::Pin;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// How long an opened SSE stream may go without producing a byte before it is
/// treated as dead. Generous on purpose — it has to clear the slowest plausible
/// wait for a first token, including a reasoning model thinking before it
/// speaks — but bounded, because "forever" is not a latency.
const SSE_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

pub struct SseRequest {
    pub url: String,
    pub headers: HeaderMap,
    pub body: serde_json::Value,
}

/// A long-lived, shared HTTP client. `reqwest::Client` owns a connection pool
/// and TLS state; reusing one avoids a fresh TLS handshake per request (H5) and
/// centralizes timeout configuration (H3). Cheap to clone (internal `Arc`).
#[derive(Debug, Clone)]
pub struct HttpClient {
    client: reqwest::Client,
}

impl HttpClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .expect("reqwest client build");
        Self { client }
    }
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

pub fn bearer_header(token: &str) -> Result<HeaderMap, ProviderError> {
    bearer_header_with_extras(token, &[])
}

/// Like [`bearer_header_with_extras`], but the key goes in a header of its own
/// (`api-key: <key>`) and no `Authorization` header is sent.
pub fn key_header_with_extras(
    name: &str,
    key: &str,
    extras: &[(&str, &str)],
) -> Result<HeaderMap, ProviderError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_bytes(name.as_bytes()).map_err(|e| crate::error::fatal(e.to_string()))?,
        HeaderValue::from_str(key).map_err(|e| crate::error::fatal(e.to_string()))?,
    );
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    for (extra, value) in extras {
        headers.insert(
            HeaderName::from_bytes(extra.as_bytes())
                .map_err(|e| crate::error::fatal(e.to_string()))?,
            HeaderValue::from_str(value).map_err(|e| crate::error::fatal(e.to_string()))?,
        );
    }
    Ok(headers)
}

pub fn bearer_header_with_extras(
    token: &str,
    extras: &[(&str, &str)],
) -> Result<HeaderMap, ProviderError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|e| crate::error::fatal(e.to_string()))?,
    );
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    for (name, value) in extras {
        headers.insert(
            HeaderName::from_bytes(name.as_bytes())
                .map_err(|e| crate::error::fatal(e.to_string()))?,
            HeaderValue::from_str(value).map_err(|e| crate::error::fatal(e.to_string()))?,
        );
    }
    Ok(headers)
}

pub fn api_key_header(key: &str) -> Result<HeaderMap, ProviderError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-api-key",
        HeaderValue::from_str(key).map_err(|e| crate::error::fatal(e.to_string()))?,
    );
    headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Ok(headers)
}

pub fn api_key_header_with_extras(
    key: &str,
    extras: &[(&str, &str)],
) -> Result<HeaderMap, ProviderError> {
    let mut headers = api_key_header(key)?;
    for (name, value) in extras {
        let header_name =
            HeaderName::from_bytes(name.as_bytes()).map_err(|e| fatal(e.to_string()))?;
        headers.insert(
            header_name,
            HeaderValue::from_str(value).map_err(|e| fatal(e.to_string()))?,
        );
    }
    Ok(headers)
}

pub fn gemini_api_key_header(key: &str) -> Result<HeaderMap, ProviderError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-goog-api-key",
        HeaderValue::from_str(key).map_err(|e| crate::error::fatal(e.to_string()))?,
    );
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Ok(headers)
}

/// Classifies a reqwest send error as retryable (connect/timeout/request) or
/// fatal (everything else).
fn classify_send_error(e: reqwest::Error) -> ProviderError {
    if e.is_timeout() || e.is_connect() || e.is_request() {
        retryable(e.to_string())
    } else {
        fatal(e.to_string())
    }
}

/// POSTs a JSON body and returns the SSE byte stream. Only the connection
/// phase (send + status) is retried (H4); once `bytes_stream()` is obtained the
/// turn is committed and mid-stream errors surface as `ProviderEvent::Error`.
pub async fn post_sse(
    http: &HttpClient,
    request: SseRequest,
    cancel: CancellationToken,
) -> Result<Pin<Box<dyn Stream<Item = Result<Bytes, ProviderError>> + Send>>, ProviderError> {
    let response = crate::retry::with_retry(cancel.clone(), || {
        let client = http.client.clone();
        let url = request.url.clone();
        let headers = request.headers.clone();
        let body = request.body.clone();
        async move {
            let req = client.post(&url).headers(headers).json(&body);
            let resp = req.send().await.map_err(classify_send_error)?;
            let status = resp.status().as_u16();
            if status >= 400 {
                let body = resp.text().await.unwrap_or_default();
                return Err(from_http_status(status, &body));
            }
            Ok(resp)
        }
    })
    .await?;

    let byte_stream = response
        .bytes_stream()
        .map(|result| result.map_err(|e| retryable(e.to_string())));

    // Idle timeout, not a total one: a long answer is fine, a silent socket is
    // not. `HttpClient` sets only `connect_timeout`, so a provider that accepts
    // the connection and then sends nothing leaves the consumer parked in
    // `next().await` with no way out — and the agent loop's wall-clock budget
    // cannot help, because it is only checked between rounds.
    //
    // The error is *yielded*, then the stream ends. Simply ending it would be
    // the same bug in a new place: the round would finish with neither a
    // completion nor an error, and the turn would end having told the UI
    // nothing.
    let guarded = futures::stream::unfold(
        (Box::pin(byte_stream), false, cancel.clone()),
        |(mut stream, finished, cancel)| async move {
            if finished {
                return None;
            }
            tokio::select! {
                _ = cancel.cancelled() => {
                    Some((Err(fatal("request cancelled")), (stream, true, cancel)))
                }
                result = tokio::time::timeout(SSE_IDLE_TIMEOUT, stream.next()) => {
                    match result {
                        Ok(Some(item)) => Some((item, (stream, false, cancel))),
                        Ok(None) => None,
                        Err(_) => {
                            let err = retryable(format!(
                                "the provider sent nothing for {}s and the connection was still open",
                                SSE_IDLE_TIMEOUT.as_secs()
                            ));
                            Some((Err(err), (stream, true, cancel)))
                        }
                    }
                }
            }
        },
    );

    Ok(Box::pin(guarded))
}

/// GETs a URL and decodes JSON. The whole request is retried on retryable
/// errors (H4) — it is a one-shot call, so there is no "mid-stream" commitment.
/// A per-request 30s timeout (H3) bounds the overall call; JSON decode
/// failures are fatal and not retried.
pub async fn get_json(
    http: &HttpClient,
    url: &str,
    headers: HeaderMap,
    cancel: CancellationToken,
) -> Result<serde_json::Value, ProviderError> {
    let url_owned = url.to_string();
    let response = crate::retry::with_retry(cancel.clone(), || {
        let client = http.client.clone();
        let url = url_owned.clone();
        let headers = headers.clone();
        async move {
            let resp = client
                .get(&url)
                .headers(headers)
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .map_err(classify_send_error)?;
            let status = resp.status().as_u16();
            if status >= 400 {
                let body = resp.text().await.unwrap_or_default();
                return Err(from_http_status(status, &body));
            }
            Ok(resp)
        }
    })
    .await?;

    response.json().await.map_err(|e| fatal(e.to_string()))
}

/// POSTs a JSON body and decodes a JSON response. The whole request is
/// retried on retryable errors (H4) — like `get_json`, this is a one-shot
/// call with no mid-stream commitment, unlike `post_sse`. A per-request 30s
/// timeout (H3) bounds the overall call; JSON decode failures are fatal and
/// not retried.
///
/// t0-8: used by the image-generation adapters, whose `images/generations`
/// and `:predict` calls are single-shot JSON in, JSON out — not SSE.
pub async fn post_json(
    http: &HttpClient,
    url: &str,
    headers: HeaderMap,
    body: serde_json::Value,
    cancel: CancellationToken,
) -> Result<serde_json::Value, ProviderError> {
    let url_owned = url.to_string();
    let response = crate::retry::with_retry(cancel.clone(), || {
        let client = http.client.clone();
        let url = url_owned.clone();
        let headers = headers.clone();
        let body = body.clone();
        async move {
            let resp = client
                .post(&url)
                .headers(headers)
                .json(&body)
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .map_err(classify_send_error)?;
            let status = resp.status().as_u16();
            if status >= 400 {
                let body = resp.text().await.unwrap_or_default();
                return Err(from_http_status(status, &body));
            }
            Ok(resp)
        }
    })
    .await?;

    response.json().await.map_err(|e| fatal(e.to_string()))
}

/// POSTs an `application/x-www-form-urlencoded` body (already encoded) and
/// decodes a JSON response: OAuth token exchanges. Not retried — a token
/// request that fails is reported, and the next chat turn asks again.
pub async fn post_form(
    http: &HttpClient,
    url: &str,
    form: String,
) -> Result<serde_json::Value, ProviderError> {
    let resp = http
        .client
        .post(url)
        .header(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        )
        .body(form)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(classify_send_error)?;
    let status = resp.status().as_u16();
    if status >= 400 {
        let body = resp.text().await.unwrap_or_default();
        return Err(from_http_status(status, &body));
    }
    resp.json().await.map_err(|e| fatal(e.to_string()))
}

/// One file sent in a multipart form.
pub struct MultipartFile {
    /// The form field the file goes in (`file` for OpenAI-style uploads).
    pub field: &'static str,
    pub file_name: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// POSTs a `multipart/form-data` body (text fields plus one file) and decodes a
/// JSON response. Retried like `post_json`. The JSON content type that the
/// shared header helpers set is dropped so reqwest can write the multipart
/// boundary. The timeout is longer than `post_json`'s because the upload is
/// audio, and the provider works through all of it before answering.
pub async fn post_multipart(
    http: &HttpClient,
    url: &str,
    mut headers: HeaderMap,
    fields: Vec<(&'static str, String)>,
    file: MultipartFile,
    cancel: CancellationToken,
) -> Result<serde_json::Value, ProviderError> {
    headers.remove(CONTENT_TYPE);
    let url_owned = url.to_string();
    let response = crate::retry::with_retry(cancel.clone(), || {
        let client = http.client.clone();
        let url = url_owned.clone();
        let headers = headers.clone();
        let fields = fields.clone();
        let part = reqwest::multipart::Part::bytes(file.bytes.clone())
            .file_name(file.file_name.clone())
            .mime_str(file.mime);
        let field = file.field;
        async move {
            let part = part.map_err(|e| fatal(e.to_string()))?;
            let mut form = reqwest::multipart::Form::new();
            for (name, value) in fields {
                form = form.text(name, value);
            }
            form = form.part(field, part);
            let resp = client
                .post(&url)
                .headers(headers)
                .multipart(form)
                .timeout(Duration::from_secs(90))
                .send()
                .await
                .map_err(classify_send_error)?;
            let status = resp.status().as_u16();
            if status >= 400 {
                let body = resp.text().await.unwrap_or_default();
                return Err(from_http_status(status, &body));
            }
            Ok(resp)
        }
    })
    .await?;

    response.json().await.map_err(|e| fatal(e.to_string()))
}
