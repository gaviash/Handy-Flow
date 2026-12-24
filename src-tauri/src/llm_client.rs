use crate::features::Reasoning;
use crate::settings::{PostProcessApiFormat, PostProcessProvider};
use futures_util::StreamExt;
use log::{debug, error, info};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, REFERER, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::error::Error as StdError;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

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

/// The tokens a reply says it used; `None` when it doesn't say, or oddly.
#[derive(Debug, Default, PartialEq, Eq)]
struct Usage {
    input: Option<u64>,
    output: Option<u64>,
    reasoning: Option<u64>,
}

/// Reads OpenAI's names, then Anthropic's.
fn usage_of(usage: &Value) -> Usage {
    let count = |names: [&str; 2]| names.iter().find_map(|n| usage.get(n)?.as_u64());
    Usage {
        input: count(["prompt_tokens", "input_tokens"]),
        output: count(["completion_tokens", "output_tokens"]),
        reasoning: usage
            .pointer("/completion_tokens_details/reasoning_tokens")
            .and_then(Value::as_u64),
    }
}

/// One request to a chat model, timed (plan 8). Its line is written when it is
/// dropped, so a call given up at its deadline has one too. Never any text.
struct ChatCall<'a> {
    provider: &'a str,
    model: &'a str,
    /// The level sent, if any.
    reasoning: Option<Reasoning>,
    system_bytes: usize,
    user_bytes: usize,
    started: Instant,
    headers: Option<Duration>,
    body: Option<Duration>,
    usage: Usage,
    status: Option<u16>,
    /// How it ended, when the status doesn't say.
    ended: &'static str,
}

impl<'a> ChatCall<'a> {
    fn new(
        provider: &'a PostProcessProvider,
        model: &'a str,
        reasoning: Option<Reasoning>,
        system_bytes: usize,
        user_bytes: usize,
    ) -> Self {
        Self {
            provider: &provider.id,
            model,
            reasoning,
            system_bytes,
            user_bytes,
            started: Instant::now(),
            headers: None,
            body: None,
            usage: Usage::default(),
            status: None,
            ended: "abandoned",
        }
    }

    async fn send(
        &mut self,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, reqwest::Error> {
        self.started = Instant::now();
        let reply = request.send().await;
        match &reply {
            Ok(response) => {
                self.headers = Some(self.started.elapsed());
                self.status = Some(response.status().as_u16());
            }
            Err(_) => self.ended = "no_response",
        }
        reply
    }

    /// The body has been read, or couldn't be.
    fn read(&mut self, ended: &'static str) {
        self.body = self
            .headers
            .map(|h| self.started.elapsed().saturating_sub(h));
        self.ended = ended;
    }

    /// Reads a success as `T`. The tokens are read apart, so nothing odd in
    /// `usage` can fail a reply.
    async fn reply<T: serde::de::DeserializeOwned>(
        &mut self,
        response: reqwest::Response,
    ) -> Result<T, String> {
        let reply = match response.bytes().await {
            Ok(bytes) => {
                if let Ok(all) = serde_json::from_slice::<Value>(&bytes) {
                    self.usage = usage_of(&all["usage"]);
                }
                // serde_json's own words may quote the reply.
                serde_json::from_slice(&bytes).map_err(|_| {
                    let details =
                        "Failed to parse API response (kind: decode): error decoding response body";
                    error!("{details}");
                    details.to_string()
                })
            }
            Err(e) => Err(report_reqwest_error("Failed to parse API response", &e)),
        };
        self.read(if reply.is_ok() { "" } else { "unreadable" });
        reply
    }

    fn line(&self) -> String {
        let ms = |d: Option<Duration>| d.map_or("-".into(), |d| format!("{} ms", d.as_millis()));
        let count = |n: Option<u64>| n.map_or("-".into(), |n| n.to_string());
        let reasoning = self
            .reasoning
            .map_or("-".into(), |r| format!("{r:?}").to_lowercase());
        let mut line = format!(
            "chat call: {} {} reasoning={reasoning} sent system {} B, user {} B; headers {}, body {}; tokens in {} out {} reasoning {} → {}",
            self.provider,
            self.model,
            self.system_bytes,
            self.user_bytes,
            ms(self.headers),
            ms(self.body),
            count(self.usage.input),
            count(self.usage.output),
            count(self.usage.reasoning),
            count(self.status.map(u64::from)),
        );
        if !self.ended.is_empty() {
            line += &format!(" {}", self.ended);
        }
        if matches!(self.ended, "abandoned" | "no_response") {
            line += &format!(" after {} ms", self.started.elapsed().as_millis());
        }
        line
    }
}

impl Drop for ChatCall<'_> {
    fn drop(&mut self) {
        let line = self.line();
        info!("{line}");
        #[cfg(test)]
        CHAT_CALL_LINES.with_borrow_mut(|lines| lines.push(line));
    }
}

#[cfg(test)]
thread_local! {
    static CHAT_CALL_LINES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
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
    let sent_level = reasoning_level.filter(|_| !is_known_rejected(&key));
    let reasoning = sent_level
        .map(|level| reasoning_params(provider, level, true))
        .unwrap_or_default();

    let mut request_body = ChatCompletionRequest {
        model: model.to_string(),
        messages,
        stream: false,
        response_format,
        reasoning,
    };

    let mut call = ChatCall::new(provider, model, sent_level, sizes.0, sizes.1);
    let mut response = call
        .send(client.post(&url).json(&request_body))
        .await
        .map_err(|e| report_reqwest_error("HTTP request failed", &e))?;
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
        info!(
            "Endpoint rejected reasoning fields (status {status}{}); retrying without them",
            error_reason(&body)
        );

        request_body.reasoning = ReasoningParams::default();
        call.ended = "retry_without_reasoning";
        call = ChatCall::new(provider, model, None, sizes.0, sizes.1);
        response = call
            .send(client.post(&url).json(&request_body))
            .await
            .map_err(|e| report_reqwest_error("HTTP retry failed", &e))?;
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
        call.read("");
        return Err(format!(
            "API request failed with status {}: {}",
            status,
            redact_key(error_text, &api_key)
        ));
    }

    let completion: ChatCompletionResponse = call.reply(response).await?;

    let Some(choice) = completion.choices.into_iter().next() else {
        return Ok(None);
    };

    // A response cut off at the provider's output limit is incomplete; pasting
    // it would silently drop the end of the dictation (or, for structured
    // output, paste unparseable JSON).
    if choice.finish_reason.as_deref() == Some("length") {
        call.ended = "truncated";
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

/// How a streamed answer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEnd {
    Done,
    /// The model's own length limit: the text is not whole.
    Cut,
}

/// Reads server-sent events, in OpenAI's or Anthropic's shape.
#[derive(Default)]
struct StreamReader {
    /// Bytes of a line still coming: it may stop inside a letter.
    rest: Vec<u8>,
    end: Option<StreamEnd>,
}

impl StreamReader {
    /// Hands over the texts in these bytes, those before an error included; an
    /// empty one when the model only thinks.
    fn feed(&mut self, bytes: &[u8], on_text: &mut impl FnMut(String)) -> Result<(), String> {
        self.rest.extend_from_slice(bytes);
        while let Some(end) = self.rest.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.rest.drain(..=end).collect();
            if let Some(text) = self.line(&line)? {
                on_text(text);
            }
        }
        Ok(())
    }

    fn line(&mut self, line: &[u8]) -> Result<Option<String>, String> {
        let line = String::from_utf8_lossy(line);
        let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else {
            return Ok(None);
        };
        if data == "[DONE]" {
            self.end.get_or_insert(StreamEnd::Done);
            return Ok(None);
        }
        // A piece lost would leave a hole in the text.
        let event = serde_json::from_str::<Value>(data)
            .map_err(|_| "The answer came damaged".to_string())?;
        self.event(&event)
    }

    fn event(&mut self, event: &Value) -> Result<Option<String>, String> {
        if let Some(error) = event.get("error").filter(|e| !e.is_null()) {
            // Its words may quote the request: only a number, or a known kind.
            const KINDS: [&str; 5] = [
                "overloaded_error",
                "rate_limit_error",
                "api_error",
                "server_error",
                "rate_limit_exceeded",
            ];
            let kind = [&error["code"], &error["type"]]
                .into_iter()
                .find_map(|v| match v.as_str() {
                    Some(s) => KINDS.contains(&s).then(|| s.to_string()),
                    None => v.as_u64().map(|n| n.to_string()),
                })
                .unwrap_or("unknown".to_string());
            return Err(format!("The answer stopped (error {kind})"));
        }
        let choice = &event["choices"][0];
        let reason = [&choice["finish_reason"], &event["delta"]["stop_reason"]]
            .into_iter()
            .find_map(Value::as_str);
        match reason {
            Some("stop" | "eos" | "end_turn" | "stop_sequence") => {
                self.end.get_or_insert(StreamEnd::Done);
            }
            // A length limit, a filter, a tool: not a whole text.
            Some(_) => self.end = Some(StreamEnd::Cut),
            None if event["type"] == "message_stop" => {
                self.end.get_or_insert(StreamEnd::Done);
            }
            None => {}
        }
        let text = [
            &choice["delta"]["content"],
            // An endpoint that doesn't stream answers in one piece.
            &choice["message"]["content"],
            &event["delta"]["text"],
        ];
        Ok(Some(
            text.into_iter()
                .find_map(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        ))
    }
}

/// Room for a whole document, on top of what a rewrite needs.
const STREAM_EXTRA_TOKENS: u32 = 4096;

/// Asks for a text and hands it over as it comes (Weaver). An empty piece
/// means the model is alive, only thinking. The caller holds the deadlines.
pub async fn stream_chat(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    user: String,
    system: String,
    reasoning_level: Option<Reasoning>,
    mut on_text: impl FnMut(String),
) -> Result<StreamEnd, String> {
    let anthropic = provider.api_format == PostProcessApiFormat::Anthropic;
    let base_url = provider.base_url.trim_end_matches('/');
    let url = format!(
        "{base_url}/{}",
        if anthropic {
            "messages"
        } else {
            "chat/completions"
        }
    );
    let client = create_client(provider, &api_key)?;
    let sizes = (system.len(), user.len());
    let message = |role: &str, content: &str| ChatMessage {
        role: role.to_string(),
        content: content.to_string(),
    };
    let body = |level: Option<Reasoning>| -> Result<Value, String> {
        let mut body = if anthropic {
            let (thinking, output_config, max_tokens) = anthropic_reasoning(model, level);
            serde_json::to_value(AnthropicMessagesRequest {
                model: model.to_string(),
                max_tokens: max_tokens + STREAM_EXTRA_TOKENS,
                messages: vec![message("user", &user)],
                system: Some(system.clone()),
                thinking,
                output_config,
            })
        } else {
            serde_json::to_value(ChatCompletionRequest {
                model: model.to_string(),
                messages: vec![message("system", &system), message("user", &user)],
                stream: true,
                response_format: None,
                reasoning: level
                    .map(|level| reasoning_params(provider, level, true))
                    .unwrap_or_default(),
            })
        }
        .map_err(|e| e.to_string())?;
        body["stream"] = Value::Bool(true);
        Ok(body)
    };

    // As for a rewrite: an endpoint may refuse the reasoning fields.
    // Its own memory: what a stream refuses says nothing about a rewrite.
    let key = format!(
        "stream|{}|{reasoning_level:?}",
        endpoint_key(provider, model)
    );
    let mut level = reasoning_level.filter(|_| !is_known_rejected(&key));
    let (mut call, response) = loop {
        let mut call = ChatCall::new(provider, model, level, sizes.0, sizes.1);
        let response = call
            .send(client.post(&url).json(&body(level)?))
            .await
            .map_err(|e| report_reqwest_error("HTTP request failed", &e))?;
        let status = response.status();
        if matches!(status.as_u16(), 400 | 422) && level.is_some() && body(level)? != body(None)? {
            call.ended = "retry_without_reasoning";
            level = None;
            continue;
        }
        if !status.is_success() {
            call.read("");
            // Without the body: it may quote the page.
            let error = format!("API request failed with status {status}");
            crate::features::note_error(&provider.id, model, &error);
            return Err(error);
        }
        if level.is_none() && reasoning_level.is_some() {
            remember_rejection(key);
        }
        break (call, response);
    };

    let mut reader = StreamReader::default();
    let json = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .is_some_and(|t| t.as_bytes().starts_with(b"application/json"));
    if json {
        // An endpoint that doesn't stream answers in one piece.
        let whole: Value = call.reply(response).await?;
        reader.event(&whole)?.into_iter().for_each(on_text);
        return reader
            .end
            .ok_or_else(|| "The answer stopped before its end".to_string());
    }
    let mut chunks = response.bytes_stream();

    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|e| {
            call.read("unreadable");
            report_reqwest_error("The answer stopped", &e)
        })?;
        reader.feed(&chunk, &mut on_text)?;
        // Said to be over: the connection may stay open.
        if reader.end.is_some() {
            break;
        }
    }
    let rest = std::mem::take(&mut reader.rest);
    let last = reader.line(&rest)?;
    last.into_iter().for_each(on_text);
    let end = reader.end;
    call.read(match end {
        Some(StreamEnd::Done) => "",
        Some(StreamEnd::Cut) => "truncated",
        None => "unreadable",
    });
    end.ok_or_else(|| "The answer stopped before its end".to_string())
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
    let sent_level = reasoning_level.filter(|_| !is_known_rejected(&cache_key));
    let (thinking, output_config, max_tokens) = anthropic_reasoning(model, sent_level);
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
    let client = create_client(provider, &api_key)?;
    let request = |body: &AnthropicMessagesRequest| client.post(&url).json(body);
    // Off sends no field.
    let sent_level = sent_level.filter(|_| body.thinking.is_some());
    let mut call = ChatCall::new(provider, model, sent_level, sizes.0, sizes.1);
    let mut response = call
        .send(request(&body))
        .await
        .map_err(|e| report_reqwest_error("HTTP request failed", &e))?;
    if matches!(response.status().as_u16(), 400 | 422) && body.thinking.is_some() {
        body.thinking = None;
        body.output_config = None;
        body.max_tokens = ANTHROPIC_MAX_TOKENS;
        call.ended = "retry_without_reasoning";
        call = ChatCall::new(provider, model, None, sizes.0, sizes.1);
        response = call
            .send(request(&body))
            .await
            .map_err(|e| report_reqwest_error("HTTP retry failed", &e))?;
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
        call.read("");
        return Err(format!(
            "API request failed with status {}: {}",
            status,
            redact_key(error_text, &api_key)
        ));
    }

    let message: AnthropicMessagesResponse = call.reply(response).await?;

    // A response cut off at the token budget is incomplete; pasting it would
    // silently drop the end of the dictation.
    if message.stop_reason.as_deref() == Some("max_tokens") {
        call.ended = "truncated";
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
        serve_responses(&[(status, body)]).await
    }

    /// Answers one request per response, in order.
    async fn serve_responses(responses: &[(&str, &str)]) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let responses: Vec<String> = responses
            .iter()
            .map(|(status, body)| {
                format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    if body.starts_with('{') { "application/json" } else { "text/event-stream" },
                    body.len()
                )
            })
            .collect();

        tokio::spawn(async move {
            for response in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0_u8; 2048];
                let _ = stream.read(&mut request).await.unwrap();
                stream.write_all(response.as_bytes()).await.unwrap();
            }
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

    /// The chat call lines written since the last look, durations as `N`.
    fn lines() -> Vec<String> {
        let ms = regex::Regex::new(r"\d+ ms").unwrap();
        CHAT_CALL_LINES
            .take()
            .iter()
            .map(|l| ms.replace_all(l, "N ms").into_owned())
            .collect()
    }

    async fn ask(
        provider: &PostProcessProvider,
        level: Option<Reasoning>,
    ) -> Result<Option<String>, String> {
        send_chat_completion_with_schema(
            provider,
            "secret-key".into(),
            "test-model",
            "my dictation".into(),
            Some("my prompt".into()),
            None,
            level,
        )
        .await
    }

    #[test]
    fn usage_is_read_for_openai_and_anthropic() {
        let usage = |v: Value| usage_of(&v);
        assert_eq!(
            usage(serde_json::json!({
                "prompt_tokens": 1200, "completion_tokens": 60,
                "completion_tokens_details": {"reasoning_tokens": 40}
            })),
            Usage {
                input: Some(1200),
                output: Some(60),
                reasoning: Some(40)
            }
        );
        assert_eq!(
            usage(serde_json::json!({"input_tokens": 900, "output_tokens": 50})),
            Usage {
                input: Some(900),
                output: Some(50),
                reasoning: None
            }
        );
        // Anything else is unknown, never an error.
        for odd in [
            Value::Null,
            serde_json::json!("none"),
            serde_json::json!([1, 2]),
            serde_json::json!({"prompt_tokens": "1200", "completion_tokens": -1,
                               "completion_tokens_details": 3}),
        ] {
            assert_eq!(usage(odd), Usage::default());
        }
    }

    #[tokio::test]
    async fn a_reply_parses_the_same_with_or_without_usage() {
        for usage in [
            "",
            r#","usage":null"#,
            r#","usage":"free""#,
            r#","usage":{"prompt_tokens":"12","input_tokens":[]}"#,
            r#","usage":{"prompt_tokens":12,"input_tokens":12}"#,
            r#","usage":{"prompt_tokens":12},"usage":1"#,
        ] {
            let openai = format!(r#"{{"choices":[{{"message":{{"content":"Hi"}}}}]{usage}}}"#);
            let url = serve_one_response("200 OK", &openai).await;
            assert_eq!(
                ask(&provider("custom", &url), None).await,
                Ok(Some("Hi".into()))
            );
            let anthropic = format!(r#"{{"content":[{{"type":"text","text":"Hi"}}]{usage}}}"#);
            let url = serve_one_response("200 OK", &anthropic).await;
            assert_eq!(
                ask(&anthropic_format_provider(&url), None).await,
                Ok(Some("Hi".into()))
            );
        }
    }

    #[tokio::test]
    async fn an_unreadable_reply_fails_with_the_same_words() {
        let url = serve_responses(&[("200 OK", "nope"); 3]).await;
        let error = reqwest::get(&url)
            .await
            .unwrap()
            .json::<ChatCompletionResponse>()
            .await
            .unwrap_err();
        let words = Err(report_reqwest_error("Failed to parse API response", &error));
        assert_eq!(ask(&provider("custom", &url), None).await, words);
        assert_eq!(ask(&anthropic_format_provider(&url), None).await, words);
    }

    #[tokio::test]
    async fn chat_call_line_holds_no_text() {
        lines();
        let body = r#"{"choices":[{"message":{"content":"the reply"}}],"usage":{"prompt_tokens":7,"completion_tokens":2}}"#;
        let url = serve_one_response("200 OK", body).await;
        ask(&provider("custom", &url), None).await.unwrap();
        let url = serve_one_response("500 Oops", "my dictation, quoted").await;
        ask(&provider("custom", &url), None).await.unwrap_err();
        let url = serve_one_response("200 OK", "not json: my dictation").await;
        ask(&provider("custom", &url), None).await.unwrap_err();
        let sent = "chat call: custom test-model reasoning=- sent system 9 B, user 12 B;";
        assert_eq!(
            lines(),
            [
                format!("{sent} headers N ms, body N ms; tokens in 7 out 2 reasoning - → 200"),
                format!("{sent} headers N ms, body N ms; tokens in - out - reasoning - → 500"),
                format!(
                    "{sent} headers N ms, body N ms; tokens in - out - reasoning - → 200 unreadable"
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_rejected_reasoning_retry_writes_two_lines() {
        let rejected = ("400 Bad Request", r#"{"error":"no such field"}"#);
        let openai = r#"{"choices":[{"message":{"content":"Hi"}}]}"#;
        let anthropic = r#"{"content":[{"type":"text","text":"Hi"}],"usage":{"input_tokens":7,"output_tokens":2}}"#;
        for (reply, tokens, format) in [
            (openai, "in - out -", PostProcessApiFormat::OpenAi),
            (anthropic, "in 7 out 2", PostProcessApiFormat::Anthropic),
        ] {
            lines();
            let url = serve_responses(&[rejected, ("200 OK", reply)]).await;
            let provider = PostProcessProvider {
                api_format: format,
                ..provider("custom", &url)
            };
            assert_eq!(
                ask(&provider, Some(Reasoning::High)).await,
                Ok(Some("Hi".into()))
            );
            let sent = "sent system 9 B, user 12 B; headers N ms";
            assert_eq!(
                lines(),
                [
                    format!("chat call: custom test-model reasoning=high {sent}, body -; tokens in - out - reasoning - → 400 retry_without_reasoning"),
                    format!("chat call: custom test-model reasoning=- {sent}, body N ms; tokens {tokens} reasoning - → 200"),
                ]
            );
        }
    }

    #[tokio::test]
    async fn a_level_that_sends_no_field_is_a_dash() {
        lines();
        let url = serve_one_response("200 OK", r#"{"content":[]}"#).await;
        let _ = ask(&anthropic_format_provider(&url), Some(Reasoning::Off)).await;
        assert!(lines()[0].contains(" reasoning=- "));
    }

    /// The slowest calls are the ones dropped at their deadline.
    #[tokio::test]
    async fn an_abandoned_or_unanswered_call_still_writes_its_line() {
        lines();
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", silent.local_addr().unwrap());
        let provider = provider("custom", &url);
        let late = tokio::time::timeout(Duration::from_millis(200), ask(&provider, None)).await;
        assert!(late.is_err());
        drop(silent);
        ask(&provider, None).await.unwrap_err();
        let sent = "chat call: custom test-model reasoning=- sent system 9 B, user 12 B; headers -, body -; tokens in - out - reasoning -";
        assert_eq!(
            lines(),
            [
                format!("{sent} → - abandoned after N ms"),
                format!("{sent} → - no_response after N ms"),
            ]
        );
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

    fn read_all(chunks: &[&[u8]]) -> (Result<String, String>, Option<StreamEnd>) {
        let mut reader = StreamReader::default();
        let mut text = String::new();
        for chunk in chunks {
            if let Err(e) = reader.feed(chunk, &mut |t| text += &t) {
                return (Err(e), reader.end);
            }
        }
        (Ok(text), reader.end)
    }

    #[test]
    fn a_stream_is_read_in_both_shapes() {
        let openai = b"data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Jeu\"}}]}\n\n: ping\ndata: {\"choices\":[{\"delta\":{\"content\":\"di\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        assert_eq!(
            read_all(&[openai]),
            (Ok("Jeudi".into()), Some(StreamEnd::Done))
        );
        let anthropic = b"event: message_start\ndata: {\"type\":\"message_start\"}\n\nevent: content_block_delta\r\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hmm\"}}\r\n\r\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Jeudi\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n";
        assert_eq!(
            read_all(&[anthropic]),
            (Ok("Jeudi".into()), Some(StreamEnd::Done))
        );
    }

    #[test]
    fn a_letter_cut_between_two_chunks_is_whole() {
        let line = "data: {\"choices\":[{\"delta\":{\"content\":\"été\"}}]}\n".as_bytes();
        for at in 1..line.len() {
            assert_eq!(
                read_all(&[&line[..at], &line[at..]]).0,
                Ok("été".into()),
                "{at}"
            );
        }
    }

    #[test]
    fn a_length_limit_stays_a_cut() {
        let openai =
            b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\ndata: [DONE]\n";
        assert_eq!(read_all(&[openai]).1, Some(StreamEnd::Cut));
        let anthropic = b"data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\ndata: {\"type\":\"message_stop\"}\n";
        assert_eq!(read_all(&[anthropic]).1, Some(StreamEnd::Cut));
    }

    #[test]
    fn an_error_inside_a_stream_never_quotes_the_request() {
        for line in [&b"data: {\"error\":{\"message\":\"PRIVATE\",\"code\":429}}\n"[..], b"data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"PRIVATE\"}}\n"] {
            let error = read_all(&[line]).0.unwrap_err();
            assert!(error.contains("429") || error.contains("overloaded_error"), "{error}");
            assert!(!error.contains("PRIVATE"), "{error}");
        }
    }

    #[test]
    fn a_damaged_piece_is_an_error_and_the_text_before_it_stays() {
        let mut reader = StreamReader::default();
        let mut text = String::new();
        let bytes = b"data: {\"choices\":[{\"delta\":{\"content\":\"Oui\"}}]}\ndata: {\"choi\ndata: {\"error\":{\"code\":\"PRIVATE text of the page\"}}\n";
        let error = reader.feed(bytes, &mut |t| text += &t).unwrap_err();
        assert_eq!(text, "Oui");
        assert!(!error.contains("choi"));
        let error = reader.feed(b"", &mut |_| {}).unwrap_err();
        assert!(!error.contains("PRIVATE"), "{error}");
    }

    async fn stream(
        status: &str,
        body: &str,
        more: &[(&str, &str)],
        reasoning: Option<Reasoning>,
        id: &str,
    ) -> (Result<StreamEnd, String>, String) {
        let mut all = vec![(status, body)];
        all.extend(more);
        let mut p = provider(id, &serve_responses(&all).await);
        if id == "anthropic" {
            p.api_format = PostProcessApiFormat::Anthropic;
        }
        let mut text = String::new();
        let end = stream_chat(
            &p,
            "k".into(),
            "m",
            "u".into(),
            "s".into(),
            reasoning,
            |t| text += &t,
        )
        .await;
        (end, text)
    }

    const GOOD: &str =
        "data: {\"choices\":[{\"delta\":{\"content\":\"Oui\"},\"finish_reason\":\"stop\"}]}\n\n";

    #[tokio::test]
    async fn a_streamed_answer_ends_well_or_says_why() {
        assert_eq!(
            stream("200 OK", GOOD, &[], None, "custom").await,
            (Ok(StreamEnd::Done), "Oui".into())
        );
        // The connection closes before the end: not a whole answer.
        let half = "data: {\"choices\":[{\"delta\":{\"content\":\"Ou\"}}]}\n\n";
        let (end, text) = stream("200 OK", half, &[], None, "custom").await;
        assert!(end.is_err() && text == "Ou");
        let (end, _) = stream("500 Oops", "PRIVATE", &[], None, "custom").await;
        assert!(!end.unwrap_err().contains("PRIVATE"));
        let anthropic = "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Oui\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n";
        assert_eq!(
            stream("200 OK", anthropic, &[], None, "anthropic").await,
            (Ok(StreamEnd::Done), "Oui".into())
        );
    }

    #[tokio::test]
    async fn a_stream_retries_without_reasoning_fields() {
        let got = stream(
            "400 Bad Request",
            "no reasoning",
            &[("200 OK", GOOD)],
            Some(Reasoning::High),
            "custom",
        )
        .await;
        assert_eq!(got, (Ok(StreamEnd::Done), "Oui".into()));
    }

    #[tokio::test]
    async fn an_endpoint_that_does_not_stream_still_answers() {
        let whole = r#"{"choices":[{"message":{"content":"Oui"},"finish_reason":"stop"}]}"#
            .to_string()
            + "\n";
        assert_eq!(
            stream("200 OK", &whole, &[], None, "custom").await,
            (Ok(StreamEnd::Done), "Oui".into())
        );
    }
}
