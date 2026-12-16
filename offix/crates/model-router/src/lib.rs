//! Model provider abstraction and HTTP implementations.
//!
//! Three provider kinds cover the product requirements:
//! * `openai`  - any OpenAI-compatible `/chat/completions` endpoint
//! * `ollama`  - native Ollama `/api/chat`
//! * `mock`    - deterministic offline provider used by tests and demos
//!
//! Anthropic-style providers can be added later behind the same trait; the
//! agent loop only depends on [`Provider`].

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Openai,
    Ollama,
    Mock,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProviderKind::Openai => "openai",
            ProviderKind::Ollama => "ollama",
            ProviderKind::Mock => "mock",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// Provider configuration. API keys live in the local providers.json file
/// (`api_key`); the optional `api_key_ref` is kept for config compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    #[serde(default)]
    pub models: Vec<ModelInfo>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub api_key_ref: Option<String>,
    /// API key stored locally in providers.json (no OS keychain).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_timeout() -> u64 {
    180
}

impl ProviderConfig {
    pub fn model(&self, model: Option<&str>) -> Result<ModelInfo> {
        if let Some(requested) = model {
            if let Some(m) = self.models.iter().find(|m| m.id == requested) {
                return Ok(m.clone());
            }
            // Unknown explicit model: still allow (many gateways accept it).
            return Ok(ModelInfo {
                id: requested.to_string(),
                display_name: None,
                context_window: None,
                enabled: true,
            });
        }
        if let Some(default) = &self.default_model {
            if let Some(m) = self.models.iter().find(|m| &m.id == default) {
                return Ok(m.clone());
            }
            // A declared default that is not listed in `models` is still usable
            // (common for gateways that accept arbitrary model names).
            return Ok(ModelInfo {
                id: default.clone(),
                display_name: None,
                context_window: None,
                enabled: true,
            });
        }
        self.models
            .iter()
            .find(|m| m.enabled)
            .cloned()
            .ok_or_else(|| anyhow!("provider {} has no enabled model", self.id))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON arguments as produced by the model (string, not object).
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: Role::System,
            content: text.into(),
            tool_calls: vec![],
            tool_call_id: None,
            name: None,
        }
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: text.into(),
            tool_calls: vec![],
            tool_call_id: None,
            name: None,
        }
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: text.into(),
            tool_calls: vec![],
            tool_call_id: None,
            name: None,
        }
    }
    pub fn tool_result(tool_call_id: impl Into<String>, name: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: Role::Tool,
            content: text.into(),
            tool_calls: vec![],
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    /// Ask the provider to emit chain-of-thought when supported.
    pub thinking: bool,
}

/// Incremental piece of a model response.
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Text(String),
    Thought(String),
    /// Partial tool-call update, keyed by the provider-assigned index.
    ToolCallDelta {
        index: usize,
        id: Option<String>,
        name: Option<String>,
        arguments: Option<String>,
    },
    Finish(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatResponse {
    pub model: String,
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
    #[serde(default)]
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Usage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderHealth {
    pub ok: bool,
    pub latency_ms: u64,
    pub models: Vec<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn id(&self) -> &str;
    fn kind(&self) -> ProviderKind;
    async fn list_models(&self) -> Result<Vec<ModelInfo>>;
    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse>;
    async fn chat_stream(&self, request: ChatRequest, tx: mpsc::Sender<Delta>) -> Result<()>;
    async fn health(&self) -> Result<ProviderHealth>;
}

/// Build a provider client from configuration plus the resolved API key.
pub fn build(config: &ProviderConfig, api_key: Option<String>) -> Result<Box<dyn Provider>> {
    match config.kind {
        ProviderKind::Openai => Ok(Box::new(OpenAiProvider::new(config.clone(), api_key)?)),
        ProviderKind::Ollama => Ok(Box::new(OllamaProvider::new(config.clone())?)),
        ProviderKind::Mock => Ok(Box::new(MockProvider::new(config.clone()))),
    }
}

// ---------------------------------------------------------------------------
// OpenAI-compatible
// ---------------------------------------------------------------------------

pub struct OpenAiProvider {
    config: ProviderConfig,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new(config: ProviderConfig, api_key: Option<String>) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs.max(5)))
            .build()?;
        Ok(Self {
            config,
            api_key,
            client,
        })
    }

    fn endpoint(&self, path: &str) -> String {
        let base = self.config.base_url.trim_end_matches('/');
        format!("{base}{path}")
    }

    fn apply_headers(&self, mut req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(key) = &self.api_key {
            if !key.is_empty() {
                req = req.header("Authorization", format!("Bearer {key}"));
            }
        }
        for (k, v) in &self.config.headers {
            req = req.header(k, v);
        }
        req
    }

    fn body(&self, request: &ChatRequest, stream: bool) -> serde_json::Value {
        let mut messages = Vec::with_capacity(request.messages.len());
        for m in &request.messages {
            let mut obj = serde_json::Map::new();
            obj.insert(
                "role".into(),
                serde_json::Value::String(match m.role {
                    Role::System => "system",
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::Tool => "tool",
                }
                .into()),
            );
            if m.role == Role::Assistant && !m.tool_calls.is_empty() {
                obj.insert(
                    "tool_calls".into(),
                    serde_json::Value::Array(
                        m.tool_calls
                            .iter()
                            .map(|tc| {
                                serde_json::json!({
                                    "id": tc.id,
                                    "type": "function",
                                    "function": { "name": tc.name, "arguments": tc.arguments }
                                })
                            })
                            .collect(),
                    ),
                );
                if !m.content.is_empty() {
                    obj.insert("content".into(), serde_json::Value::String(m.content.clone()));
                }
            } else {
                obj.insert("content".into(), serde_json::Value::String(m.content.clone()));
            }
            if let Some(id) = &m.tool_call_id {
                obj.insert("tool_call_id".into(), serde_json::Value::String(id.clone()));
            }
            messages.push(serde_json::Value::Object(obj));
        }
        let mut body = serde_json::json!({
            "model": request.model,
            "messages": messages,
            "stream": stream,
        });
        if !request.tools.is_empty() {
            body["tools"] = serde_json::Value::Array(
                request
                    .tools
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "type": "function",
                            "function": {
                                "name": t.name,
                                "description": t.description,
                                "parameters": t.parameters,
                            }
                        })
                    })
                    .collect(),
            );
            body["tool_choice"] = serde_json::Value::String("auto".into());
        }
        if let Some(temp) = request.temperature {
            body["temperature"] = serde_json::json!(temp);
        }
        if let Some(max) = request.max_tokens {
            body["max_tokens"] = serde_json::json!(max);
        }
        body
    }
}

#[async_trait]
impl Provider for OpenAiProvider {
    fn id(&self) -> &str {
        &self.config.id
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Openai
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>> {
        if !self.config.models.is_empty() {
            return Ok(self.config.models.clone());
        }
        let req = self.apply_headers(self.client.get(self.endpoint("/models")));
        let resp = req.send().await.context("GET /models")?;
        if !resp.status().is_success() {
            return Err(anyhow!("/models returned {}", resp.status()));
        }
        let json: serde_json::Value = resp.json().await?;
        let mut out = Vec::new();
        if let Some(data) = json.get("data").and_then(|d| d.as_array()) {
            for item in data {
                if let Some(id) = item.get("id").and_then(|i| i.as_str()) {
                    out.push(ModelInfo {
                        id: id.to_string(),
                        display_name: None,
                        context_window: None,
                        enabled: true,
                    });
                }
            }
        }
        Ok(out)
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse> {
        let body = self.body(&request, false);
        let req = self
            .apply_headers(self.client.post(self.endpoint("/chat/completions")))
            .json(&body);
        let resp = req.send().await.context("POST /chat/completions")?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(anyhow!("chat failed ({status}): {}", truncate(&text, 500)));
        }
        let json: serde_json::Value = serde_json::from_str(&text)?;
        let choice = json
            .get("choices")
            .and_then(|c| c.get(0))
            .ok_or_else(|| anyhow!("response has no choices"))?;
        let message = choice.get("message").cloned().unwrap_or_default();
        let content = message
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or_default()
            .to_string();
        let mut tool_calls = Vec::new();
        if let Some(calls) = message.get("tool_calls").and_then(|c| c.as_array()) {
            for call in calls {
                tool_calls.push(ToolCall {
                    id: call
                        .get("id")
                        .and_then(|i| i.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    name: call
                        .get("function")
                        .and_then(|f| f.get("name"))
                        .and_then(|n| n.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    arguments: call
                        .get("function")
                        .and_then(|f| f.get("arguments"))
                        .and_then(|a| a.as_str())
                        .unwrap_or("{}")
                        .to_string(),
                });
            }
        }
        let usage = json.get("usage").and_then(|u| serde_json::from_value(u.clone()).ok());
        Ok(ChatResponse {
            model: json
                .get("model")
                .and_then(|m| m.as_str())
                .unwrap_or(&request.model)
                .to_string(),
            text: content,
            tool_calls,
            finish_reason: choice
                .get("finish_reason")
                .and_then(|f| f.as_str())
                .map(|s| s.to_string()),
            usage,
        })
    }

    async fn chat_stream(&self, request: ChatRequest, tx: mpsc::Sender<Delta>) -> Result<()> {
        let body = self.body(&request, true);
        let req = self
            .apply_headers(self.client.post(self.endpoint("/chat/completions")))
            .json(&body);
        let resp = req.send().await.context("POST /chat/completions (stream)")?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("chat stream failed ({status}): {}", truncate(&text, 500)));
        }
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.context("read stream chunk")?;
            buf.push_str(&String::from_utf8_lossy(&chunk));
            loop {
                let Some(pos) = buf.find("\n\n").or_else(|| buf.find("\r\n\r\n")) else {
                    break;
                };
                let sep = if buf[pos..].starts_with("\r\n\r\n") { 4 } else { 2 };
                let frame = buf[..pos].to_string();
                buf.drain(..pos + sep);
                for line in frame.lines() {
                    let line = line.trim();
                    let Some(data) = line.strip_prefix("data:") else {
                        continue;
                    };
                    let data = data.trim();
                    if data == "[DONE]" {
                        let _ = tx.send(Delta::Finish("stop".into())).await;
                        return Ok(());
                    }
                    if data.is_empty() {
                        continue;
                    }
                    let Ok(json) = serde_json::from_str::<serde_json::Value>(data) else {
                        continue;
                    };
                    let Some(choice) = json.get("choices").and_then(|c| c.get(0)) else {
                        continue;
                    };
                    let delta = choice.get("delta").cloned().unwrap_or_default();
                    if let Some(reasoning) = delta
                        .get("reasoning_content")
                        .or_else(|| delta.get("reasoning"))
                        .and_then(|r| r.as_str())
                    {
                        if !reasoning.is_empty() {
                            let _ = tx.send(Delta::Thought(reasoning.to_string())).await;
                        }
                    }
                    if let Some(content) = delta.get("content").and_then(|c| c.as_str()) {
                        if !content.is_empty() {
                            let _ = tx.send(Delta::Text(content.to_string())).await;
                        }
                    }
                    if let Some(calls) = delta.get("tool_calls").and_then(|c| c.as_array()) {
                        for call in calls {
                            let index = call.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
                            let id = call.get("id").and_then(|i| i.as_str()).map(|s| s.to_string());
                            let name = call
                                .get("function")
                                .and_then(|f| f.get("name"))
                                .and_then(|n| n.as_str())
                                .map(|s| s.to_string());
                            let arguments = call
                                .get("function")
                                .and_then(|f| f.get("arguments"))
                                .and_then(|a| a.as_str())
                                .map(|s| s.to_string());
                            let _ = tx
                                .send(Delta::ToolCallDelta {
                                    index,
                                    id,
                                    name,
                                    arguments,
                                })
                                .await;
                        }
                    }
                    if let Some(reason) = choice.get("finish_reason").and_then(|f| f.as_str()) {
                        let _ = tx.send(Delta::Finish(reason.to_string())).await;
                    }
                }
            }
        }
        Ok(())
    }

    async fn health(&self) -> Result<ProviderHealth> {
        let started = std::time::Instant::now();
        let models = self.list_models().await?;
        Ok(ProviderHealth {
            ok: !models.is_empty(),
            latency_ms: started.elapsed().as_millis() as u64,
            models: models.into_iter().map(|m| m.id).collect(),
            message: None,
        })
    }
}

// ---------------------------------------------------------------------------
// Ollama
// ---------------------------------------------------------------------------

pub struct OllamaProvider {
    config: ProviderConfig,
    client: reqwest::Client,
}

impl OllamaProvider {
    pub fn new(config: ProviderConfig) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs.max(5)))
            .build()?;
        Ok(Self { config, client })
    }
    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.config.base_url.trim_end_matches('/'), path)
    }
}

#[async_trait]
impl Provider for OllamaProvider {
    fn id(&self) -> &str {
        &self.config.id
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Ollama
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>> {
        if !self.config.models.is_empty() {
            return Ok(self.config.models.clone());
        }
        let resp = self.client.get(self.endpoint("/api/tags")).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("/api/tags returned {}", resp.status()));
        }
        let json: serde_json::Value = resp.json().await?;
        let mut out = Vec::new();
        if let Some(models) = json.get("models").and_then(|m| m.as_array()) {
            for m in models {
                if let Some(name) = m.get("name").and_then(|n| n.as_str()) {
                    out.push(ModelInfo {
                        id: name.to_string(),
                        display_name: None,
                        context_window: None,
                        enabled: true,
                    });
                }
            }
        }
        Ok(out)
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse> {
        let messages: Vec<serde_json::Value> = request
            .messages
            .iter()
            .map(|m| {
                serde_json::json!({
                    "role": match m.role { Role::System => "system", Role::User => "user", Role::Assistant => "assistant", Role::Tool => "tool" },
                    "content": m.content,
                })
            })
            .collect();
        let mut body = serde_json::json!({
            "model": request.model,
            "messages": messages,
            "stream": false,
        });
        if !request.tools.is_empty() {
            body["tools"] = serde_json::Value::Array(
                request
                    .tools
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "type": "function",
                            "function": { "name": t.name, "description": t.description, "parameters": t.parameters }
                        })
                    })
                    .collect(),
            );
        }
        let resp = self
            .client
            .post(self.endpoint("/api/chat"))
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(anyhow!("ollama chat failed ({status}): {}", truncate(&text, 500)));
        }
        let json: serde_json::Value = serde_json::from_str(&text)?;
        let message = json.get("message").cloned().unwrap_or_default();
        let content = message
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or_default()
            .to_string();
        let mut tool_calls = Vec::new();
        if let Some(calls) = message.get("tool_calls").and_then(|c| c.as_array()) {
            for (idx, call) in calls.iter().enumerate() {
                let f = call.get("function").cloned().unwrap_or_default();
                tool_calls.push(ToolCall {
                    id: format!("call_{idx}"),
                    name: f.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string(),
                    arguments: f
                        .get("arguments")
                        .map(|a| a.to_string())
                        .unwrap_or_else(|| "{}".into()),
                });
            }
        }
        let usage = json.get("prompt_eval_count").and_then(|v| v.as_u64()).map(|p| Usage {
            prompt_tokens: p,
            completion_tokens: json
                .get("eval_count")
                .and_then(|v| v.as_u64())
                .unwrap_or_default(),
            total_tokens: p
                + json.get("eval_count").and_then(|v| v.as_u64()).unwrap_or_default(),
        });
        Ok(ChatResponse {
            model: json
                .get("model")
                .and_then(|m| m.as_str())
                .unwrap_or(&request.model)
                .to_string(),
            text: content,
            tool_calls,
            finish_reason: json
                .get("done_reason")
                .and_then(|r| r.as_str())
                .map(|s| s.to_string()),
            usage,
        })
    }

    async fn chat_stream(&self, request: ChatRequest, tx: mpsc::Sender<Delta>) -> Result<()> {
        let messages: Vec<serde_json::Value> = request
            .messages
            .iter()
            .map(|m| {
                serde_json::json!({
                    "role": match m.role { Role::System => "system", Role::User => "user", Role::Assistant => "assistant", Role::Tool => "tool" },
                    "content": m.content,
                })
            })
            .collect();
        let body = serde_json::json!({
            "model": request.model,
            "messages": messages,
            "stream": true,
        });
        let resp = self
            .client
            .post(self.endpoint("/api/chat"))
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("ollama stream failed ({status}): {}", truncate(&text, 500)));
        }
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim().to_string();
                buf.drain(..pos + 1);
                if line.is_empty() {
                    continue;
                }
                let Ok(json) = serde_json::from_str::<serde_json::Value>(&line) else {
                    continue;
                };
                let message = json.get("message").cloned().unwrap_or_default();
                if let Some(content) = message.get("content").and_then(|c| c.as_str()) {
                    if !content.is_empty() {
                        let _ = tx.send(Delta::Text(content.to_string())).await;
                    }
                }
                if json.get("done").and_then(|d| d.as_bool()).unwrap_or(false) {
                    let _ = tx.send(Delta::Finish("stop".into())).await;
                }
            }
        }
        Ok(())
    }

    async fn health(&self) -> Result<ProviderHealth> {
        let started = std::time::Instant::now();
        let models = self.list_models().await?;
        Ok(ProviderHealth {
            ok: !models.is_empty(),
            latency_ms: started.elapsed().as_millis() as u64,
            models: models.into_iter().map(|m| m.id).collect(),
            message: None,
        })
    }
}

// ---------------------------------------------------------------------------
// Mock (offline, deterministic)
// ---------------------------------------------------------------------------

pub struct MockProvider {
    config: ProviderConfig,
}

impl MockProvider {
    pub fn new(config: ProviderConfig) -> Self {
        Self { config }
    }

    fn script(request: &ChatRequest) -> String {
        let last_user = request
            .messages
            .iter()
            .rev()
            .find(|m| m.role == Role::User)
            .map(|m| m.content.clone())
            .unwrap_or_default();
        if last_user.contains("__tool__") {
            return String::new();
        }
        format!(
            "（本地模拟模型）收到请求：{}\n这是离线演示回复，配置真实 Provider 后可接入云端或本地模型。",
            last_user.chars().take(80).collect::<String>()
        )
    }

    fn tool_call_requested(request: &ChatRequest) -> Option<ToolCall> {
        let last_user = request
            .messages
            .iter()
            .rev()
            .find(|m| m.role == Role::User)
            .map(|m| m.content.clone())
            .unwrap_or_default();
        // Deterministic trigger used by the e2e script.
        if let Some(rest) = last_user.strip_prefix("__tool__") {
            let rest = rest.trim();
            if rest.is_empty() {
                return None;
            }
            let (name, args) = match rest.split_once(char::is_whitespace) {
                Some((name, args)) => (name.trim(), args.trim()),
                None => (rest, ""),
            };
            if name.is_empty() {
                return None;
            }
            return Some(ToolCall {
                id: format!("mock_call_{}", uuid::Uuid::new_v4()),
                name: name.to_string(),
                arguments: if args.is_empty() { "{}".into() } else { args.to_string() },
            });
        }
        None
    }
}

#[async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &str {
        &self.config.id
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>> {
        if self.config.models.is_empty() {
            Ok(vec![ModelInfo {
                id: "mock-1".into(),
                display_name: Some("Mock Model".into()),
                context_window: Some(8192),
                enabled: true,
            }])
        } else {
            Ok(self.config.models.clone())
        }
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse> {
        if let Some(call) = Self::tool_call_requested(&request) {
            return Ok(ChatResponse {
                model: request.model.clone(),
                text: String::new(),
                tool_calls: vec![call],
                finish_reason: Some("tool_calls".into()),
                usage: None,
            });
        }
        Ok(ChatResponse {
            model: request.model.clone(),
            text: Self::script(&request),
            tool_calls: vec![],
            finish_reason: Some("stop".into()),
            usage: None,
        })
    }

    async fn chat_stream(&self, request: ChatRequest, tx: mpsc::Sender<Delta>) -> Result<()> {
        if let Some(call) = Self::tool_call_requested(&request) {
            let _ = tx
                .send(Delta::ToolCallDelta {
                    index: 0,
                    id: Some(call.id),
                    name: Some(call.name),
                    arguments: Some(call.arguments),
                })
                .await;
            let _ = tx.send(Delta::Finish("tool_calls".into())).await;
            return Ok(());
        }
        let text = Self::script(&request);
        for chunk in text.as_bytes().chunks(6) {
            let piece = String::from_utf8_lossy(chunk).to_string();
            let _ = tx.send(Delta::Text(piece)).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let _ = tx.send(Delta::Finish("stop".into())).await;
        Ok(())
    }

    async fn health(&self) -> Result<ProviderHealth> {
        Ok(ProviderHealth {
            ok: true,
            latency_ms: 1,
            models: vec!["mock-1".into()],
            message: Some("offline mock provider".into()),
        })
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        text.to_string()
    } else {
        let mut end = max;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &text[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_config() -> ProviderConfig {
        ProviderConfig {
            id: "mock".into(),
            name: "Mock".into(),
            kind: ProviderKind::Mock,
            base_url: "mock://local".into(),
            models: vec![],
            default_model: Some("mock-1".into()),
            api_key_ref: None,
            api_key: None,
            headers: BTreeMap::new(),
            timeout_secs: 5,
            enabled: true,
        }
    }

    #[tokio::test]
    async fn mock_streams_text() {
        let provider = MockProvider::new(mock_config());
        let (tx, mut rx) = mpsc::channel(16);
        let req = ChatRequest {
            model: "mock-1".into(),
            messages: vec![ChatMessage::user("你好")],
            tools: vec![],
            temperature: None,
            max_tokens: None,
            thinking: false,
        };
        let handle = tokio::spawn(async move { provider.chat_stream(req, tx).await });
        let mut text = String::new();
        while let Some(delta) = rx.recv().await {
            if let Delta::Text(t) = delta {
                text.push_str(&t);
            }
        }
        handle.await.unwrap().unwrap();
        assert!(text.contains("本地模拟模型"));
    }

    #[test]
    fn provider_model_resolution() {
        let cfg = mock_config();
        assert_eq!(cfg.model(None).unwrap().id, "mock-1");
        assert_eq!(cfg.model(Some("custom")).unwrap().id, "custom");
    }
}