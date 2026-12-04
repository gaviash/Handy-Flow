use crate::features::Reasoning;
use crate::settings::{PostProcessApiFormat, PostProcessProvider};
use log::{debug, error, info};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, REFERER, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::error::Error as StdError;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Serialize)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct JsonSchema {
    name: String,
    strict: bool,
    schema: Value,
}

#[derive(Debug, Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    format_type: String,
    json_schema: JsonSchema,
}

#[derive(Debug, Serialize, Clone, Default, PartialEq)]
struct ReasoningConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exclude: Option<bool>,
}

/// Request fields used to ask an endpoint to skip reasoning/thinking.
/// Providers disagree on the field name and accepted values, so at most one of
/// these is set per request (see `reasoning_disable_params`).
#[derive(Debug, Serialize, Clone, Default, PartialEq)]
struct ReasoningParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<ReasoningConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_template_kwargs: Option<Value>,
}

impl ReasoningParams {
    fn is_empty(&self) -> bool {
        self.reasoning_effort.is_none()
            && self.reasoning.is_none()
            && self.thinking.is_none()
            && self.chat_template_kwargs.is_none()
    }
}

/// Pick the reasoning-disable request fields an endpoint understands.
/// Unknown endpoints get the common OpenAI-style field; if they reject it,
/// the request is retried without it (see `send_chat_completion_with_schema`).
fn reasoning_disable_params(provider: &PostProcessProvider) -> ReasoningParams {
    let base_url = provider.base_url.to_lowercase();
    if base_url.contains("api.deepseek.com") {
        // DeepSeek rejects reasoning_effort "none" and uses its own field:
        // https://api-docs.deepseek.com/guides/thinking_mode
        ReasoningParams {
            thinking: Some(serde_json::json!({ "type": "disabled" })),
            ..Default::default()
        }
    } else if base_url.contains("api.cloudflare.com") {
        // Workers AI (Gemma) ignores reasoning_effort and thinks for seconds;
        // the chat template switch turns it off (~1 s instead of 4-14 s).
        ReasoningParams {
            chat_template_kwargs: Some(serde_json::json!({ "enable_thinking": false })),
            ..Default::default()
        }
    } else if provider.id == "openrouter" {
        // OpenRouter nested object; exclude:true also keeps reasoning text out
        // of the response so it can't pollute structured-output JSON parsing
        ReasoningParams {
            reasoning: Some(ReasoningConfig {
                effort: Some("none".to_string()),
                exclude: Some(true),
            }),
            ..Default::default()
        }
    } else {
        ReasoningParams {
            reasoning_effort: Some("none".to_string()),
            ..Default::default()
        }
    }
}

fn reasoning_params(
    provider: &PostProcessProvider,
    level: Reasoning,
    model_reasons: bool,
) -> ReasoningParams {
    let effort = match level {
        Reasoning::Off => return reasoning_disable_params(provider),
        Reasoning::Low => "low",
        Reasoning::Medium => "medium",
        Reasoning::High => "high",
    };
    let mut params = ReasoningParams::default();
    if !model_reasons {
        return params;
    }
    let base_url = provider.base_url.to_ascii_lowercase();
    if base_url.contains("api.deepseek.com") {
        params.thinking = Some(serde_json::json!({ "type": "enabled" }));
    } else if base_url.contains("api.cloudflare.com") {
        params.chat_template_kwargs = Some(serde_json::json!({ "enable_thinking": true }));
    } else if provider.id == "openrouter" {
        params.reasoning = Some(ReasoningConfig {
            effort: Some(effort.into()),
            exclude: Some(true),
        });
    } else {
        params.reasoning_effort = Some(effort.into());
    }
    params
}

/// Endpoints (base_url|model) that rejected the reasoning-disable fields with a
/// 4xx. Remembered for the lifetime of the process so every dictation after the
/// first skips the doomed attempt and goes straight to a plain request.
fn reasoning_rejections() -> &'static Mutex<HashSet<String>> {
    static REJECTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    REJECTED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn endpoint_key(provider: &PostProcessProvider, model: &str) -> String {
    format!("{}|{}", provider.base_url.trim_end_matches('/'), model)
}

fn is_known_rejected(key: &str) -> bool {
    reasoning_rejections()
        .lock()
        .map(|set| set.contains(key))
        .unwrap_or(false)
}

fn remember_rejection(key: String) {
    if let Ok(mut set) = reasoning_rejections().lock() {
        set.insert(key);
    }
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
    #[serde(flatten)]
    reasoning: ReasoningParams,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

/// Plan 8: the tokens a reply reports; `None` when absent or unreadable.
#[derive(Debug, Default, PartialEq)]
struct Usage {
    input: Option<u64>,
    output: Option<u64>,
    reasoning: Option<u64>,
}

/// The `usage` counts of a reply body, OpenAI-compatible (`prompt_tokens`,
/// `completion_tokens`, `completion_tokens_details.reasoning_tokens`) or
/// Anthropic (`input_tokens`, `output_tokens`). Read apart from the reply,
/// which decodes exactly as before plan 8 (`decode_reply`).
fn usage_of(body: &[u8]) -> Usage {
    // Only `usage` is kept; the rest of the reply is skipped, not built.
    #[derive(Deserialize)]
    struct Counts {
        usage: Option<Value>,
    }
    let counts = serde_json::from_slice::<Counts>(body).ok();
    let usage = counts.as_ref().and_then(|c| c.usage.as_ref());
    let n = |path: &[&str]| path.iter().try_fold(usage?, |v, k| v.get(k))?.as_u64();
    Usage {
        input: n(&["prompt_tokens"]).or_else(|| n(&["input_tokens"])),
        output: n(&["completion_tokens"]).or_else(|| n(&["output_tokens"])),
        reasoning: n(&["completion_tokens_details", "reasoning_tokens"]),
    }
}

/// Plan 8: a provider or model id as the log may show it. A configured id
/// can hold anything (a URL, words, a new line): only an identifier-shaped
/// one is written, anything else is "other".
pub(crate) fn log_id(id: &str) -> String {
    let plain = (1..=80).contains(&id.len())
        && !id.contains("://")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./@:".contains(c));
    if plain { id } else { "other" }.to_string()
}

/// What `response.json()` did, from a body also read for its token counts:
/// the same decoding, the same error text (never the body's values).
fn decode_reply<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|_| {
        let details =
            "Failed to parse API response (kind: decode): error decoding response body".to_string();
        error!("{details}");
        details
    })
}

/// Plan 8: writes a measurement line (kept for the tests to read).
fn emit(line: String) {
    #[cfg(test)]
    LOGGED.lock().unwrap().push(line.clone());
    info!("{line}");
}

#[cfg(test)]
static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Plan 8: "provider model#tag" for the log. A model id may be anything the
/// user typed, so only a stable tag of it is written (FNV-1a, 32 bits): the
/// analysis names the tags of the models it knows.
pub(crate) fn log_target(provider: &str, model: &str) -> String {
    let tag = model.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    format!("{} model#{tag:08x}", log_id(provider))
}

/// Who a chat request went to and how much it sent, in bytes; no text.
fn call_label(provider: &str, model: &str, reasoning: &str, system: usize, user: usize) -> String {
    let target = log_target(provider, model);
    format!("{target} reasoning={reasoning} sent system {system} B, user {user} B")
}

fn chat_call_line(
    label: &str,
    headers: Option<Duration>,
    body: Option<Duration>,
    usage: &Usage,
    outcome: &str,
) -> String {
    let ms = |d: Option<Duration>| d.map_or("-".into(), |d| format!("{} ms", d.as_millis()));
    let n = |v: Option<u64>| v.map_or("-".into(), |v| v.to_string());
    format!(
        "chat call: {label}; headers {}, body {}; tokens in {} out {} reasoning {} → {outcome}",
        ms(headers),
        ms(body),
        n(usage.input),
        n(usage.output),
        n(usage.reasoning)
    )
}

/// Plan 8: logs one chat request, once: when its answer is read, when it
/// fails, or when it is dropped unanswered (a timeout, Escape).
struct CallLog {
    label: String,
    started: std::time::Instant,
    headers: Option<Duration>,
    done: bool,
}

impl CallLog {
    fn start(label: String) -> Self {
        Self {
            label,
            started: std::time::Instant::now(),
            headers: None,
            done: false,
        }
    }

    /// The response's status and headers arrived.
    fn headers(&mut self) {
        self.headers = Some(self.started.elapsed());
    }

    fn finish(&mut self, usage: &Usage, outcome: &str) {
        let body = self
            .headers
            .map(|h| self.started.elapsed().saturating_sub(h));
        emit(chat_call_line(
            &self.label,
            self.headers,
            body,
            usage,
            outcome,
        ));
        self.done = true;
    }
}

impl Drop for CallLog {
    fn drop(&mut self) {
        if !self.done {
            let outcome = format!("abandoned after {} ms", self.started.elapsed().as_millis());
            emit(chat_call_line(
                &self.label,
                self.headers,
                None,
                &Usage::default(),
                &outcome,
            ));
        }
    }
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessageResponse,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatMessageResponse {
    content: Option<String>,
}

/// Output budget for Anthropic Messages requests, where `max_tokens` is
/// required. Ample for a cleaned-up dictation.
const ANTHROPIC_MAX_TOKENS: u32 = 4096;

#[derive(Debug, Serialize)]
struct AnthropicMessagesRequest {
    model: String,
    max_tokens: u32,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_config: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct AnthropicMessagesResponse {
    content: Vec<AnthropicContentBlock>,
    stop_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum AnthropicContentBlock {
    Text {
        text: String,
    },
    /// Thinking and any other non-text blocks
    #[serde(other)]
    Other,
}

impl AnthropicMessagesResponse {
    fn into_text(self) -> Option<String> {
        let text: String = self
            .content
            .into_iter()
            .filter_map(|block| match block {
                AnthropicContentBlock::Text { text } => Some(text),
                AnthropicContentBlock::Other => None,
            })
            .collect();
        (!text.is_empty()).then_some(text)
    }
}

/// Build headers for API requests based on provider type
fn build_headers(provider: &PostProcessProvider, api_key: &str) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();

    // Common headers
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        REFERER,
        HeaderValue::from_static("https://github.com/gaviash/Handy-Flow"),
    );
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static("Handy-Flow (+https://github.com/gaviash/Handy-Flow)"),
    );
    headers.insert("X-Title", HeaderValue::from_static("Handy Flow"));

    // Provider-specific auth headers
    if provider.api_format == PostProcessApiFormat::Anthropic {
        headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    }
    if !api_key.is_empty() {
        if provider.api_format == PostProcessApiFormat::Anthropic {
            headers.insert(
                "x-api-key",
                HeaderValue::from_str(api_key)
                    .map_err(|e| format!("Invalid API key header value: {}", e))?,
            );
        } else {
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {}", api_key))
                    .map_err(|e| format!("Invalid authorization header value: {}", e))?,
            );
        }
    }

    Ok(headers)
}

/// HTTP client with provider-specific headers. The headers are set per
/// request, so every instance can share one connection pool and consecutive
/// requests reuse an open connection instead of a new TCP + TLS handshake.
struct ProviderClient {
    client: &'static reqwest::Client,
    headers: HeaderMap,
}

impl ProviderClient {
    fn post(&self, url: &str) -> reqwest::RequestBuilder {
        self.client.post(url).headers(self.headers.clone())
    }

    fn get(&self, url: &str) -> reqwest::RequestBuilder {
        self.client.get(url).headers(self.headers.clone())
    }
}

/// Why a provider refused a request: its error code and short message. Never
/// the rest of the body: `failed_generation` quotes the dictation.
pub(crate) fn error_reason(body: &str) -> String {
    let code = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().map(str::to_string))
        // An identifier (json_validate_failed), never free text.
        .filter(|c| {
            c.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.')
        })
        .map(|c| format!(", {}", c.chars().take(60).collect::<String>()))
        .unwrap_or_default();
    // The code only: a message may quote what was sent (plan 3, K).
    code
}

/// Process-wide client. A short idle timeout and TCP keepalive keep the pool
/// from handing out connections that died during sleep or a network change.
/// The shared client, for another API on the same pool (speech by API).
pub(crate) fn shared_http_client() -> Result<&'static reqwest::Client, String> {
    shared_client()
}

fn shared_client() -> Result<&'static reqwest::Client, String> {
    static SHARED: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = SHARED.get() {
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .pool_idle_timeout(Duration::from_secs(30))
        .tcp_keepalive(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| report_reqwest_error("Failed to build HTTP client", &e))?;
    Ok(SHARED.get_or_init(|| client))
}

/// Create an HTTP client with provider-specific headers
fn create_client(provider: &PostProcessProvider, api_key: &str) -> Result<ProviderClient, String> {
    Ok(ProviderClient {
        client: shared_client()?,
        headers: build_headers(provider, api_key)?,
    })
}

/// Format a bounded error source chain.
///
/// `reqwest::Error`'s Display implementation intentionally gives only a short
/// summary. Nested causes contain the useful transport details, such as a
/// certificate validation failure, an HTTP/2 error, or a connection reset.
/// Callers must skip source types whose Display text can quote payload data.
fn error_source_chain(error: &(dyn StdError + 'static)) -> Vec<String> {
    let mut causes = Vec::new();
    let mut source = error.source();

    // Defensive cap in case a third-party error exposes a cyclic source chain.
    for _ in 0..16 {
        let Some(cause) = source else {
            break;
        };
        causes.push(cause.to_string());
        source = cause.source();
    }

    causes
}

fn reqwest_error_kinds(error: &reqwest::Error) -> String {
    let mut kinds = Vec::new();

    if error.is_builder() {
        kinds.push("builder");
    }
    if error.is_connect() {
        kinds.push("connect");
    }
    if error.is_request() {
        kinds.push("request");
    }
    if error.is_redirect() {
        kinds.push("redirect");
    }
    if error.is_timeout() {
        kinds.push("timeout");
    }
    if error.is_status() {
        kinds.push("status");
    }
    if error.is_body() {
        kinds.push("body");
    }
    if error.is_decode() {
        kinds.push("decode");
    }
    if error.is_upgrade() {
        kinds.push("upgrade");
    }

    if kinds.is_empty() {
        "unknown".to_string()
    } else {
        kinds.join(", ")
    }
}

fn sanitized_url(url: &reqwest::Url) -> String {
    let mut url = url.clone();

    // Custom endpoints should not contain credentials or query-string tokens,
    // but omit them from diagnostics in case one does.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);

    url.to_string()
}

fn sanitized_url_for_log(url: &str) -> String {
    reqwest::Url::parse(url)
        .map(|url| sanitized_url(&url))
        // Do not echo an invalid URL: the parse failure might have been caused
        // by sensitive data entered in the custom endpoint field.
        .unwrap_or_else(|_| "<invalid URL>".to_string())
}

fn report_reqwest_error(context: &str, error: &reqwest::Error) -> String {
    let kinds = reqwest_error_kinds(error);
    let url = error
        .url()
        .map(sanitized_url)
        .map(|url| format!(", url: {url}"))
        .unwrap_or_default();

    // serde_json's error text can quote values from a malformed response. That
    // response may contain transcription content, so retain the useful decode
    // classification but never put its nested source in logs or UI errors.
    let causes = if error.is_decode() {
        Vec::new()
    } else {
        error_source_chain(error)
    };
    let cause_details = if !causes.is_empty() {
        format!(": caused by: {}", causes.join(" -> "))
    } else if error.url().is_none() {
        // Reqwest's short Display text is safe when it cannot append a raw URL.
        format!(": {error}")
    } else {
        // The sanitized URL is already included above. Avoid formatting the
        // original error because its Display implementation includes the raw URL.
        String::new()
    };

    let details = format!("{context} (kind: {kinds}{url}){cause_details}");
    error!("{details}");
    details
}

fn redact_key(text: String, api_key: &str) -> String {
    if api_key.is_empty() {
        text
    } else {
        text.replace(api_key, "[REDACTED]")
    }
}

/// Send a chat completion request to an OpenAI-compatible API
/// Returns Ok(Some(content)) on success, Ok(None) if response has no content,
/// or Err on actual errors (HTTP, parsing, etc.)
/// POSTs `body` to `url` with the provider's headers; the reply's body.
/// Errors read like a chat completion's ("API request failed with status …").
pub(crate) async fn post_json(
    provider: &PostProcessProvider,
    api_key: String,
    url: &str,
    body: &serde_json::Value,
) -> Result<String, String> {
    let client = create_client(provider, &api_key)?;
    debug!("Sending request to: {}", sanitized_url_for_log(url));
    let response = client
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|e| report_reqwest_error("HTTP request failed", &e))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| report_reqwest_error("Failed to read API response", &e))?;
    if !status.is_success() {
        return Err(format!(
            "API request failed with status {}: {}",
            status,
            redact_key(text, &api_key)
        ));
    }
    Ok(text)
}

pub async fn send_chat_completion(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    prompt: String,
    reasoning_level: Option<Reasoning>,
) -> Result<Option<String>, String> {
    send_chat_completion_with_schema(
        provider,
        api_key,
        model,
        prompt,
        None,
        None,
        reasoning_level,
    )
    .await
}

/// Send a chat completion request with structured output support.
/// When json_schema is provided, uses structured outputs mode.
/// system_prompt is used as the system message when provided.
///
/// When a reasoning level is supplied, use the fields the endpoint is expected to understand. Not every OpenAI-compatible
/// endpoint accepts them (DeepSeek, Gemini's compat layer, and some OpenRouter
/// upstreams reject with 400), so a 400/422 answer to such a request triggers
/// one retry without the fields, and the rejection is remembered per
/// (base_url, model) so later requests skip the failing attempt entirely.
pub async fn send_chat_completion_with_schema(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    user_content: String,
    system_prompt: Option<String>,
    json_schema: Option<Value>,
    reasoning_level: Option<Reasoning>,
) -> Result<Option<String>, String> {
    let reply = chat_with_schema(
        provider,
        api_key,
        model,
        user_content,
        system_prompt,
        json_schema,
        reasoning_level,
    )
    .await;
    if let Err(e) = &reply {
        crate::features::note_error(&provider.id, model, e);
    }
    reply
}

async fn chat_with_schema(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    user_content: String,
    system_prompt: Option<String>,
    json_schema: Option<Value>,
    reasoning_level: Option<Reasoning>,
) -> Result<Option<String>, String> {
    if provider.api_format == PostProcessApiFormat::Anthropic {
        return send_anthropic_message(
            provider,
            api_key,
            model,
            user_content,
            system_prompt,
            reasoning_level,
        )
        .await;
    }
    let base_url = provider.base_url.trim_end_matches('/');
    let url = format!("{}/chat/completions", base_url);

    debug!(
        "Sending chat completion request to: {}",
        sanitized_url_for_log(&url)
    );

    let client = create_client(provider, &api_key)?;
    let sizes = (
        system_prompt.as_ref().map_or(0, String::len),
        user_content.len(),
    );

    // Build messages vector
    let mut messages = Vec::new();

    // Add system prompt if provided
    if let Some(system) = system_prompt {
        messages.push(ChatMessage {
            role: "system".to_string(),
            content: system,
        });
    }

    // Add user message
    messages.push(ChatMessage {
        role: "user".to_string(),
        content: user_content,
    });

    // Build response_format if schema is provided
    let response_format = json_schema.map(|schema| ResponseFormat {
        format_type: "json_schema".to_string(),
        json_schema: JsonSchema {
            name: "transcription_output".to_string(),
            strict: true,
            schema,
        },
    });

    // An endpoint may reject "none" and accept a positive level, or vice versa.
    let key = format!("{}|{reasoning_level:?}", endpoint_key(provider, model));
    let reasoning = reasoning_level
        .filter(|_| !is_known_rejected(&key))
        .map(|level| reasoning_params(provider, level, true))
        .unwrap_or_default();

    let mut request_body = ChatCompletionRequest {
        model: model.to_string(),
        messages,
        stream: false,
        response_format,
        reasoning,
    };
    let log_call = |reasoning: &ReasoningParams| {
        let level = match reasoning_level {
            Some(level) if !reasoning.is_empty() => format!("{level:?}").to_lowercase(),
            _ => "none".to_string(),
        };
        CallLog::start(call_label(&provider.id, model, &level, sizes.0, sizes.1))
    };

    let mut call = log_call(&request_body.reasoning);
    let mut response = match client.post(&url).json(&request_body).send().await {
        Ok(response) => response,
        Err(e) => {
            call.finish(&Usage::default(), "network_error");
            return Err(report_reqwest_error("HTTP request failed", &e));
        }
    };
    call.headers();
    let mut status = response.status();
    debug!(
        "Chat completion response received with status {} over {:?} from {}",
        status,
        response.version(),
        sanitized_url(response.url())
    );

    // A 400/422 on a request carrying reasoning fields is usually
    // the endpoint rejecting those fields — retry once without them.
    if !status.is_success()
        && matches!(status.as_u16(), 400 | 422)
        && !request_body.reasoning.is_empty()
    {
        // Why, before the retry replaces the response: it may be no reasoning matter.
        let body = response.text().await.unwrap_or_default();
        call.finish(
            &Usage::default(),
            &format!("{} retry_without_reasoning", status.as_u16()),
        );
        info!(
            "Endpoint rejected reasoning fields (status {status}{}); retrying without them",
            error_reason(&body)
        );

        request_body.reasoning = ReasoningParams::default();
        call = log_call(&request_body.reasoning);
        response = match client.post(&url).json(&request_body).send().await {
            Ok(response) => response,
            Err(e) => {
                call.finish(&Usage::default(), "network_error");
                return Err(report_reqwest_error("HTTP retry failed", &e));
            }
        };
        call.headers();
        status = response.status();
        debug!(
            "Chat completion retry response received with status {} over {:?} from {}",
            status,
            response.version(),
            sanitized_url(response.url())
        );

        if status.is_success() {
            info!(
                "Retry without reasoning fields succeeded; '{}' (model '{}') will skip them from now on",
                sanitized_url_for_log(base_url), model
            );
            remember_rejection(key);
        }
    }

    if !status.is_success() {
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|e| report_reqwest_error("Failed to read API error response", &e));
        call.finish(&Usage::default(), status.as_str());
        return Err(format!(
            "API request failed with status {}: {}",
            status,
            redact_key(error_text, &api_key)
        ));
    }

    let body = match response.bytes().await {
        Ok(body) => body,
        Err(e) => {
            call.finish(
                &Usage::default(),
                &format!("{} unreadable", status.as_u16()),
            );
            return Err(report_reqwest_error("Failed to parse API response", &e));
        }
    };
    let decoded = decode_reply::<ChatCompletionResponse>(&body);
    let outcome = match decoded {
        Ok(_) => status.as_str().to_string(),
        Err(_) => format!("{} unreadable", status.as_u16()),
    };
    call.finish(&usage_of(&body), &outcome);
    let completion = decoded?;

    let Some(choice) = completion.choices.into_iter().next() else {
        return Ok(None);
    };

    // A response cut off at the provider's output limit is incomplete; pasting
    // it would silently drop the end of the dictation (or, for structured
    // output, paste unparseable JSON).
    if choice.finish_reason.as_deref() == Some("length") {
        return Err("Response was truncated at the provider's output token limit".to_string());
    }

    Ok(choice.message.content.and_then(|content| {
        let visible = crate::actions::strip_think_block(&content);
        (!visible.trim().is_empty()).then(|| visible.to_owned())
    }))
}

fn anthropic_reasoning(
    model: &str,
    level: Option<Reasoning>,
) -> (Option<Value>, Option<Value>, u32) {
    let (effort, budget) = match level {
        None | Some(Reasoning::Off) => return (None, None, ANTHROPIC_MAX_TOKENS),
        Some(Reasoning::Low) => ("low", 1024),
        Some(Reasoning::Medium) => ("medium", 2048),
        Some(Reasoning::High) => ("high", 4096),
    };
    let version = model
        .strip_prefix("claude-")
        .and_then(|id| id.split_once('-'));
    let adaptive = version
        .and_then(|(_, version)| {
            let mut parts = version.split('-');
            Some((
                parts.next()?.parse::<u32>().ok()?,
                parts
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(0),
            ))
        })
        .is_some_and(|(major, minor)| major > 4 || (major == 4 && (6..100).contains(&minor)));
    if adaptive {
        (
            Some(serde_json::json!({ "type": "adaptive" })),
            Some(serde_json::json!({ "effort": effort })),
            ANTHROPIC_MAX_TOKENS + budget,
        )
    } else {
        (
            Some(serde_json::json!({ "type": "enabled", "budget_tokens": budget })),
            None,
            ANTHROPIC_MAX_TOKENS + budget,
        )
    }
}

/// Use the native Messages API for Anthropic-format providers.
async fn send_anthropic_message(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    prompt: String,
    system: Option<String>,
    reasoning_level: Option<Reasoning>,
) -> Result<Option<String>, String> {
    let url = format!("{}/messages", provider.base_url.trim_end_matches('/'));

    debug!(
        "Sending Anthropic Messages request to: {}",
        sanitized_url_for_log(&url)
    );

    let cache_key = format!("{}|{reasoning_level:?}", endpoint_key(provider, model));
    let (thinking, output_config, max_tokens) = anthropic_reasoning(
        model,
        reasoning_level.filter(|_| !is_known_rejected(&cache_key)),
    );
    let sizes = (system.as_ref().map_or(0, String::len), prompt.len());
    let mut body = AnthropicMessagesRequest {
        model: model.to_string(),
        max_tokens,
        messages: vec![ChatMessage {
            role: "user".to_string(),
            content: prompt,
        }],
        system,
        thinking,
        output_config,
    };
    let log_call = |body: &AnthropicMessagesRequest| {
        let level = match reasoning_level {
            Some(level) if body.thinking.is_some() => format!("{level:?}").to_lowercase(),
            _ => "none".to_string(),
        };
        CallLog::start(call_label(&provider.id, model, &level, sizes.0, sizes.1))
    };
    let client = create_client(provider, &api_key)?;
    let request = |body: &AnthropicMessagesRequest| client.post(&url).json(body).send();
    let mut call = log_call(&body);
    let mut response = match request(&body).await {
        Ok(response) => response,
        Err(e) => {
            call.finish(&Usage::default(), "network_error");
            return Err(report_reqwest_error("HTTP request failed", &e));
        }
    };
    call.headers();
    if matches!(response.status().as_u16(), 400 | 422) && body.thinking.is_some() {
        call.finish(
            &Usage::default(),
            &format!("{} retry_without_reasoning", response.status().as_u16()),
        );
        body.thinking = None;
        body.output_config = None;
        body.max_tokens = ANTHROPIC_MAX_TOKENS;
        call = log_call(&body);
        response = match request(&body).await {
            Ok(response) => response,
            Err(e) => {
                call.finish(&Usage::default(), "network_error");
                return Err(report_reqwest_error("HTTP retry failed", &e));
            }
        };
        call.headers();
        if response.status().is_success() {
            remember_rejection(cache_key);
        }
    }
    let status = response.status();
    debug!(
        "Anthropic Messages response received with status {} over {:?} from {}",
        status,
        response.version(),
        sanitized_url(response.url())
    );

    if !status.is_success() {
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|e| report_reqwest_error("Failed to read API error response", &e));
        call.finish(&Usage::default(), status.as_str());
        return Err(format!(
            "API request failed with status {}: {}",
            status,
            redact_key(error_text, &api_key)
        ));
    }

    let body = match response.bytes().await {
        Ok(body) => body,
        Err(e) => {
            call.finish(
                &Usage::default(),
                &format!("{} unreadable", status.as_u16()),
            );
            return Err(report_reqwest_error("Failed to parse API response", &e));
        }
    };
    let decoded = decode_reply::<AnthropicMessagesResponse>(&body);
    let outcome = match decoded {
        Ok(_) => status.as_str().to_string(),
        Err(_) => format!("{} unreadable", status.as_u16()),
    };
    call.finish(&usage_of(&body), &outcome);
    let message = decoded?;

    // A response cut off at the token budget is incomplete; pasting it would
    // silently drop the end of the dictation.
    if message.stop_reason.as_deref() == Some("max_tokens") {
        return Err(format!(
            "Response was truncated at the {} token limit",
            ANTHROPIC_MAX_TOKENS
        ));
    }

    Ok(message.into_text())
}

/// Fetch available models from an OpenAI-compatible API
/// Returns a list of model IDs
pub async fn fetch_models(
    provider: &PostProcessProvider,
    api_key: String,
) -> Result<Vec<String>, String> {
    let base_url = provider.base_url.trim_end_matches('/');
    let endpoint = provider.models_endpoint.as_deref().unwrap_or("/models");
    let url = format!(
        "{base_url}/{endpoint}",
        endpoint = endpoint.trim_start_matches('/')
    );

    debug!("Fetching models from: {}", sanitized_url_for_log(&url));

    let client = create_client(provider, &api_key)?;

    let response = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| report_reqwest_error("Failed to fetch models", &e))?;

    let status = response.status();
    debug!(
        "Model list response received with status {} over {:?} from {}",
        status,
        response.version(),
        sanitized_url(response.url())
    );
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }

    let parsed: serde_json::Value = response
        .json()
        .await
        .map_err(|e| report_reqwest_error("Failed to parse model list response", &e))?;

    let mut models = Vec::new();

    // Handle OpenAI format: { data: [ { id: "..." }, ... ] }
    if let Some(data) = parsed.get("data").and_then(|d| d.as_array()) {
        for entry in data {
            if let Some(id) = entry.get("id").and_then(|i| i.as_str()) {
                models.push(id.to_string());
            } else if let Some(name) = entry.get("name").and_then(|n| n.as_str()) {
                models.push(name.to_string());
            }
        }
    }
    // Handle array format: [ "model1", "model2", ... ]
    else if let Some(array) = parsed.as_array() {
        for entry in array {
            if let Some(model) = entry.as_str() {
                models.push(model.to_string());
            }
        }
    }

    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Debug)]
    struct TestError {
        message: &'static str,
        source: Option<Box<TestError>>,
    }

    impl fmt::Display for TestError {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str(self.message)
        }
    }

    impl StdError for TestError {
        fn source(&self) -> Option<&(dyn StdError + 'static)> {
            self.source
                .as_deref()
                .map(|source| source as &(dyn StdError + 'static))
        }
    }

    fn provider(id: &str, base_url: &str) -> PostProcessProvider {
        PostProcessProvider {
            id: id.to_string(),
            label: id.to_string(),
            base_url: base_url.to_string(),
            allow_base_url_edit: true,
            models_endpoint: None,
            supports_structured_output: false,
            api_format: PostProcessApiFormat::OpenAi,
        }
    }

    fn anthropic_format_provider(base_url: &str) -> PostProcessProvider {
        PostProcessProvider {
            api_format: PostProcessApiFormat::Anthropic,
            ..provider("custom", base_url)
        }
    }

    fn request_json(reasoning: ReasoningParams) -> Value {
        let request = ChatCompletionRequest {
            model: "test-model".to_string(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: "hi".to_string(),
            }],
            stream: false,
            response_format: None,
            reasoning,
        };
        serde_json::to_value(&request).unwrap()
    }

    async fn serve_one_response(status: &str, body: &str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );

        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).await.unwrap();
            stream.write_all(response.as_bytes()).await.unwrap();
        });

        format!("http://{address}")
    }

    #[test]
    fn error_source_chain_includes_all_nested_causes() {
        let error = TestError {
            message: "request failed",
            source: Some(Box::new(TestError {
                message: "TLS handshake failed",
                source: Some(Box::new(TestError {
                    message: "unknown certificate authority",
                    source: None,
                })),
            })),
        };

        assert_eq!(
            error_source_chain(&error),
            vec!["TLS handshake failed", "unknown certificate authority"]
        );
    }

    #[test]
    fn log_url_sanitization_removes_credentials_and_tokens() {
        let url = "https://user:password@example.com/v1/models?api_key=secret#private";
        assert_eq!(sanitized_url_for_log(url), "https://example.com/v1/models");
    }

    #[test]
    fn invalid_log_urls_are_not_echoed() {
        assert_eq!(
            sanitized_url_for_log("not a URL containing secret"),
            "<invalid URL>"
        );
    }

    #[tokio::test]
    async fn decode_error_does_not_echo_response_values() {
        let base_url =
            serve_one_response("200 OK", r#"{"choices":"PRIVATE TRANSCRIPTION CONTENT"}"#).await;
        let error = reqwest::get(base_url)
            .await
            .unwrap()
            .json::<ChatCompletionResponse>()
            .await
            .unwrap_err();

        let details = report_reqwest_error("Failed to parse API response", &error);
        assert!(details.contains("kind: decode"));
        assert!(!details.contains("PRIVATE TRANSCRIPTION CONTENT"));
    }

    #[tokio::test]
    async fn a_bad_reply_fails_with_the_same_text_as_before_plan_8() {
        let bad = r#"{"choices":"PRIVATE TRANSCRIPTION CONTENT"}"#;
        let before = report_reqwest_error(
            "Failed to parse API response",
            &reqwest::get(serve_one_response("200 OK", bad).await)
                .await
                .unwrap()
                .json::<ChatCompletionResponse>()
                .await
                .unwrap_err(),
        );
        let now = decode_reply::<ChatCompletionResponse>(bad.as_bytes()).unwrap_err();
        assert_eq!(now, before);
        assert!(!now.contains("PRIVATE"));
    }

    #[tokio::test]
    async fn raw_error_url_is_not_reintroduced_without_a_source() {
        let base_url = serve_one_response("400 Bad Request", "bad request").await;
        let error = reqwest::get(format!(
            "{base_url}/private?api_key=SECRET_QUERY_TOKEN#private"
        ))
        .await
        .unwrap()
        .error_for_status()
        .unwrap_err();

        let details = report_reqwest_error("Request failed", &error);
        assert!(details.contains(&format!("url: {base_url}/private")));
        assert!(!details.contains("SECRET_QUERY_TOKEN"));
        assert!(!details.contains("#private"));
    }

    #[test]
    fn requests_explicitly_disable_streaming() {
        let json = request_json(ReasoningParams::default());
        assert_eq!(json["stream"], false);
    }

    #[test]
    fn default_reasoning_params_serialize_to_no_fields() {
        let json = request_json(ReasoningParams::default());
        assert!(json.get("reasoning_effort").is_none());
        assert!(json.get("reasoning").is_none());
        assert!(json.get("thinking").is_none());
    }

    #[test]
    fn custom_provider_uses_top_level_reasoning_effort() {
        let params = reasoning_disable_params(&provider("custom", "http://localhost:11434/v1"));
        let json = request_json(params);
        assert_eq!(json["reasoning_effort"], "none");
        assert!(json.get("reasoning").is_none());
        assert!(json.get("thinking").is_none());
    }

    #[test]
    fn openrouter_uses_nested_reasoning_object() {
        let params =
            reasoning_disable_params(&provider("openrouter", "https://openrouter.ai/api/v1"));
        let json = request_json(params);
        assert!(json.get("reasoning_effort").is_none());
        assert_eq!(json["reasoning"]["effort"], "none");
        assert_eq!(json["reasoning"]["exclude"], true);
        assert!(json.get("thinking").is_none());
    }

    #[test]
    fn cloudflare_turns_thinking_off_in_the_chat_template() {
        let params = reasoning_disable_params(&provider(
            "cloudflare",
            "https://api.cloudflare.com/client/v4/accounts/x/ai/v1",
        ));
        let json = request_json(params);
        assert!(json.get("reasoning_effort").is_none());
        assert_eq!(json["chat_template_kwargs"]["enable_thinking"], false);
    }

    #[test]
    fn deepseek_base_url_uses_thinking_disabled() {
        let params = reasoning_disable_params(&provider("custom", "https://api.deepseek.com"));
        let json = request_json(params);
        assert!(json.get("reasoning_effort").is_none());
        assert!(json.get("reasoning").is_none());
        assert_eq!(json["thinking"]["type"], "disabled");
    }

    #[test]
    fn a_reply_parses_the_same_whatever_its_usage() {
        let deep = format!("{}1{}", "[".repeat(130), "]".repeat(130));
        assert!(
            serde_json::from_str::<Value>(&deep).is_err(),
            "past serde_json's depth"
        );
        let usages = [
            String::new(),
            r#","usage":{"prompt_tokens":10,"completion_tokens":3}"#.to_string(),
            r#","usage":{"prompt_tokens":"10","completion_tokens":null}"#.to_string(),
            r#","usage":"none""#.to_string(),
            // Read before plan 8, when usage was ignored.
            r#","usage":{"prompt_tokens":1},"usage":{"prompt_tokens":2}"#.to_string(),
            format!(r#","usage":{deep}"#),
        ];
        for usage in &usages {
            let openai =
                format!(r#"{{"choices":[{{"message":{{"content":"Bonjour."}}}}]{usage}}}"#);
            let reply: ChatCompletionResponse = serde_json::from_str(&openai).unwrap();
            assert_eq!(
                reply.choices[0].message.content.as_deref(),
                Some("Bonjour.")
            );
            let anthropic = format!(r#"{{"content":[],"stop_reason":null{usage}}}"#);
            assert!(serde_json::from_str::<AnthropicMessagesResponse>(&anthropic).is_ok());
            // The counts are read apart, and never fail.
            let _ = usage_of(openai.as_bytes());
        }
        let deep_body = format!(r#"{{"usage":{deep}}}"#);
        assert_eq!(usage_of(deep_body.as_bytes()), Usage::default());
    }

    /// Answers each connection in turn, then stops.
    async fn serve_responses(responses: &[(&'static str, &'static str)]) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let responses = responses.to_vec();
        tokio::spawn(async move {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await.unwrap();
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        format!("http://{address}")
    }

    /// The plan 8 lines logged for `model` (tests run alongside: one model each).
    fn lines_for(model: &str) -> Vec<String> {
        LOGGED
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains(model))
            .cloned()
            .collect()
    }

    #[test]
    fn a_rejected_reasoning_retry_logs_two_lines() {
        tauri::async_runtime::block_on(async {
            let url = serve_responses(&[
                (
                    "400 Bad Request",
                    r#"{"error":{"message":"unknown field"}}"#,
                ),
                (
                    "200 OK",
                    r#"{"choices":[{"message":{"content":"Bonjour."}}]}"#,
                ),
            ])
            .await;
            let reply = chat_with_schema(
                &provider("plan8-retry", &url),
                String::new(),
                "plan8-retry-model",
                "salut".into(),
                Some("system".into()),
                None,
                Some(Reasoning::High),
            )
            .await;
            assert_eq!(reply, Ok(Some("Bonjour.".to_string())));
        });
        let lines = lines_for("plan8-retry model#");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("reasoning=high"), "{}", lines[0]);
        assert!(
            lines[0].ends_with("→ 400 retry_without_reasoning"),
            "{}",
            lines[0]
        );
        assert!(lines[1].contains("reasoning=none"), "{}", lines[1]);
        assert!(lines[1].ends_with("→ 200"), "{}", lines[1]);
        assert!(lines
            .iter()
            .all(|l| !l.contains("salut") && !l.contains("127.0.0.1")));
    }

    #[test]
    fn a_network_error_logs_one_line() {
        // A port nothing listens on any more.
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let reply = tauri::async_runtime::block_on(chat_with_schema(
            &provider("plan8-network", &format!("http://{closed}")),
            String::new(),
            "plan8-network-model",
            "salut".into(),
            None,
            None,
            None,
        ));
        assert!(reply.is_err());
        let lines = lines_for("plan8-network model#");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].ends_with("→ network_error"), "{}", lines[0]);
    }

    /// A reply body holding `usage`.
    fn raw(usage: &Value) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({ "usage": usage })).unwrap()
    }

    #[test]
    fn usage_is_read_for_openai_and_anthropic() {
        let openai = serde_json::json!({
            "prompt_tokens": 1200,
            "completion_tokens": 60,
            "completion_tokens_details": { "reasoning_tokens": 400 }
        });
        assert_eq!(
            usage_of(&raw(&openai)),
            Usage {
                input: Some(1200),
                output: Some(60),
                reasoning: Some(400)
            }
        );
        let anthropic = serde_json::json!({ "input_tokens": 900, "output_tokens": 40 });
        assert_eq!(
            usage_of(&raw(&anthropic)),
            Usage {
                input: Some(900),
                output: Some(40),
                reasoning: None
            }
        );
        // Unreadable counts are unknown, never an error.
        let odd = serde_json::json!({ "prompt_tokens": "1200" });
        assert_eq!(usage_of(&raw(&odd)), Usage::default());
        assert_eq!(usage_of(b"not json"), Usage::default());
    }

    #[test]
    fn a_log_id_keeps_only_an_identifier() {
        for id in [
            "@cf/google/gemma-4-26b-a4b-it",
            "openai/gpt-oss-120b",
            "custom-1733",
        ] {
            assert_eq!(log_id(id), id);
        }
        // A configured id may hold anything: a URL, words, a new line.
        for id in [
            "https://x.io/m",
            "https://x.io/m?key=abc",
            "Texte prive",
            "model\nsecret",
            "",
            &"a".repeat(81),
        ] {
            assert_eq!(log_id(id), "other", "{id:?}");
        }
    }

    #[test]
    fn a_model_is_logged_as_a_stable_tag_only() {
        // FNV-1a, so the analysis can name the tags of known models.
        assert_eq!(
            log_target("cloudflare", "@cf/google/gemma-4-26b-a4b-it"),
            "cloudflare model#c8b4fc2a"
        );
        assert_eq!(
            log_target("groq", "whisper-large-v3-turbo"),
            "groq model#f2bccb78"
        );
        // A model the user named is never written.
        let custom = log_target("custom-1733", "Projet-Confidentiel");
        assert_eq!(custom, "custom-1733 model#1e4944bc");
        assert!(!custom.contains("Projet"));
    }

    #[test]
    fn chat_call_line_holds_sizes_times_and_tokens_only() {
        let ms = Duration::from_millis;
        let what = call_label(
            "cloudflare",
            "@cf/google/gemma-4-26b-a4b-it",
            "high",
            2100,
            1500,
        );
        let usage = Usage {
            input: Some(1200),
            output: Some(60),
            reasoning: None,
        };
        assert_eq!(
            chat_call_line(&what, Some(ms(950)), Some(ms(40)), &usage, "200"),
            "chat call: cloudflare model#c8b4fc2a reasoning=high sent system 2100 B, \
             user 1500 B; headers 950 ms, body 40 ms; tokens in 1200 out 60 reasoning - → 200"
        );
        assert_eq!(
            chat_call_line(&what, None, None, &Usage::default(), "unfinished"),
            "chat call: cloudflare model#c8b4fc2a reasoning=high sent system 2100 B, \
             user 1500 B; headers -, body -; tokens in - out - reasoning - → unfinished"
        );
    }

    #[test]
    fn reasoning_params_is_empty_tracks_all_fields() {
        assert!(ReasoningParams::default().is_empty());
        assert!(!ReasoningParams {
            reasoning_effort: Some("none".to_string()),
            ..Default::default()
        }
        .is_empty());
        assert!(!ReasoningParams {
            thinking: Some(serde_json::json!({ "type": "disabled" })),
            ..Default::default()
        }
        .is_empty());
    }

    #[test]
    fn rejection_memo_is_keyed_by_base_url_and_model() {
        let deepseek = provider("custom", "https://api.deepseek.com/");
        let key = endpoint_key(&deepseek, "deepseek-chat");
        assert_eq!(key, "https://api.deepseek.com|deepseek-chat");
        assert!(!is_known_rejected(&key));
        remember_rejection(key.clone());
        assert!(is_known_rejected(&key));
        // A different model on the same endpoint is tracked separately
        assert!(!is_known_rejected(&endpoint_key(&deepseek, "other-model")));
    }

    #[test]
    fn anthropic_format_uses_api_key_headers() {
        let headers = build_headers(
            &anthropic_format_provider("https://example.com/anthropic/v1"),
            "key",
        )
        .unwrap();
        assert_eq!(headers["x-api-key"], "key");
        assert_eq!(headers["anthropic-version"], "2023-06-01");
        assert!(headers.get(AUTHORIZATION).is_none());

        let headers =
            build_headers(&provider("custom", "http://localhost:11434/v1"), "key").unwrap();
        assert_eq!(headers[AUTHORIZATION], "Bearer key");
        assert!(headers.get("x-api-key").is_none());
    }

    #[test]
    fn anthropic_request_carries_required_max_tokens() {
        let request = AnthropicMessagesRequest {
            system: None,
            thinking: None,
            output_config: None,
            model: "claude-haiku".to_string(),
            max_tokens: ANTHROPIC_MAX_TOKENS,
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: "hi".to_string(),
            }],
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["max_tokens"], ANTHROPIC_MAX_TOKENS);
        assert_eq!(json["messages"][0]["role"], "user");
        assert!(json.get("stream").is_none());
        assert!(json.get("reasoning_effort").is_none());
    }

    #[test]
    fn anthropic_response_keeps_only_text_blocks() {
        let response: AnthropicMessagesResponse = serde_json::from_str(
            r#"{"content":[{"type":"thinking","thinking":"hmm"},{"type":"text","text":"Hello"},{"type":"text","text":" world"}]}"#,
        )
        .unwrap();
        assert_eq!(response.into_text().as_deref(), Some("Hello world"));

        let empty: AnthropicMessagesResponse = serde_json::from_str(r#"{"content":[]}"#).unwrap();
        assert_eq!(empty.into_text(), None);
    }

    #[test]
    fn reasoning_effort_matches_the_provider_and_off_keeps_the_old_fields() {
        let groq = provider("groq", "https://api.groq.com/openai/v1");
        let openrouter = provider("openrouter", "https://openrouter.ai/api/v1");
        let deepseek = provider("custom", "https://api.deepseek.com/v1");
        let cloudflare = provider("cloudflare", "https://api.cloudflare.com/client/v4");
        assert_eq!(
            serde_json::to_value(reasoning_params(&groq, Reasoning::Medium, true)).unwrap(),
            serde_json::json!({"reasoning_effort":"medium"})
        );
        assert!(reasoning_params(&groq, Reasoning::Medium, false).is_empty());
        assert_eq!(
            serde_json::to_value(reasoning_params(&openrouter, Reasoning::High, true)).unwrap(),
            serde_json::json!({"reasoning":{"effort":"high","exclude":true}})
        );
        for endpoint in [groq, openrouter, deepseek, cloudflare] {
            assert_eq!(
                reasoning_params(&endpoint, Reasoning::Off, true),
                reasoning_disable_params(&endpoint)
            );
        }
    }

    #[tokio::test]
    async fn anthropic_format_parses_messages_response() {
        let base_url = serve_one_response(
            "200 OK",
            r#"{"type":"message","role":"assistant","content":[{"type":"text","text":"Cleaned text"}]}"#,
        )
        .await;
        let result = send_chat_completion(
            &anthropic_format_provider(&base_url),
            "key".to_string(),
            "claude-haiku",
            "raw text".to_string(),
            Some(Reasoning::Off),
        )
        .await;
        assert_eq!(result, Ok(Some("Cleaned text".to_string())));
    }

    #[tokio::test]
    async fn chat_completion_treats_thought_without_visible_text_as_empty() {
        let base_url = serve_one_response(
            "200 OK",
            r#"{"choices":[{"message":{"content":"<think>thinking only</think>"},"finish_reason":"stop"}]}"#,
        ).await;
        let result = send_chat_completion(
            &provider("custom", &base_url),
            "".into(),
            "test-model",
            "raw text".into(),
            None,
        )
        .await;
        assert_eq!(result, Ok(None));
    }

    #[tokio::test]
    async fn chat_completion_rejects_truncated_response() {
        let base_url = serve_one_response(
            "200 OK",
            r#"{"choices":[{"message":{"content":"Cut off"},"finish_reason":"length"}]}"#,
        )
        .await;
        let result = send_chat_completion(
            &provider("custom", &base_url),
            "key".to_string(),
            "test-model",
            "raw text".to_string(),
            None,
        )
        .await;
        assert!(result.unwrap_err().contains("truncated"));
    }

    #[tokio::test]
    async fn anthropic_format_rejects_truncated_response() {
        let base_url = serve_one_response(
            "200 OK",
            r#"{"type":"message","stop_reason":"max_tokens","content":[{"type":"text","text":"Cut off"}]}"#,
        )
        .await;
        let result = send_chat_completion(
            &anthropic_format_provider(&base_url),
            "key".to_string(),
            "claude-haiku",
            "raw text".to_string(),
            Some(Reasoning::Off),
        )
        .await;
        assert!(result.unwrap_err().contains("truncated"));
    }
}
