//! JSON-RPC method dispatch for `POST /interact`.

use crate::sse;
use crate::AppState;
use action_plan::{ActionPlan, ActionResult, Limits};
use app_core::agent::{AgentRunner, HostContext, TurnParams};
use app_core::AgentEvent;
use bytes::Bytes;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

pub enum Outcome {
    Json(Value),
    Stream(ReceiverStream<Bytes>),
}

pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_INTERNAL: i64 = -32000;

pub fn rpc_error(code: i64, message: impl Into<String>) -> Outcome {
    Outcome::Json(json!({
        "jsonrpc": "2.0",
        "error": { "code": code, "message": message.into() }
    }))
}

pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self {
            code: ERR_INVALID_PARAMS,
            message: msg.into(),
        }
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            code: ERR_INTERNAL,
            message: msg.into(),
        }
    }
}

pub async fn dispatch(state: Arc<AppState>, method: &str, params: Value) -> Result<Outcome, RpcError> {
    match method {
        "ping" => Ok(Outcome::Json(json!({
            "pong": true,
            "version": state.core.version,
            "protocol_version": app_core::PROTOCOL_VERSION,
        }))),
        "session/new" => session_new(state, params).await,
        "session/load" | "session/history" => session_load(state, params).await,
        "session/list" => session_list(state).await,
        "session/prompt" => session_prompt(state, params).await,
        "session/cancel" => session_cancel(state, params).await,
        "session/close" => session_close(state, params, false).await,
        "session/discard" => session_close(state, params, true).await,
        "session/tool_result" => session_tool_result(state, params).await,
        "session/action_result" => session_action_result(state, params).await,
        "permission/response" => permission_response(state, params).await,
        "model/custom/list" | "models/list" => Ok(Outcome::Json(json!({
            "providers": state.core.providers.public_providers(),
        }))),
        "model/custom/add" => model_add(state, params).await,
        "model/custom/update" => model_update(state, params).await,
        "model/custom/remove" => model_remove(state, params).await,
        "model/custom/toggle_model" => model_toggle(state, params).await,
        "model/custom/probe" => model_probe(state, params).await,
        "model/custom/health" => model_health(state, params).await,
        "skill/catalog" => Ok(Outcome::Json(serde_json::to_value(
            state
                .core
                .skills
                .catalog_for_host(
                    params
                        .get("host_kind")
                        .or_else(|| params.get("host"))
                        .and_then(|v| v.as_str()),
                ),
        )
        .unwrap_or(json!({"skills": []})))),
        "skill/preview" => skill_preview(state, params).await,
        "skill/import" => skill_import(state, params).await,
        "skill/upload" => skill_upload(state, params).await,
        "skill/delete" => skill_delete(state, params).await,
        "skill/toggle" => skill_toggle(state, params).await,
        "tools/list" => Ok(Outcome::Json(json!({
            "tools": state.core.tools.specs().iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
            })).collect::<Vec<_>>(),
        }))),
        "settings/get" => Ok(Outcome::Json(settings_view(&state))),
        "settings/update" => settings_update(state, params).await,
        "diagnostics/status" => Ok(Outcome::Json(status_view(&state))),
        "diagnostics/logs" => diagnostics_logs(state, params).await,
        "diagnostics/report" => Ok(Outcome::Json(report_view(&state))),
        "workspace/local_path" | "workspace/get_file" => workspace_file(state, params).await,
        "legacy/prompts/status" => Ok(Outcome::Json(json!({
            "supported": false,
            "reason": "login-free build has no cloud prompt library; use local skills",
        }))),
        "legacy/prompts/items" => Ok(Outcome::Json(json!({"items": []}))),
        "legacy/prompts/detect" | "legacy/prompts/preview" | "legacy/prompts/commit" => {
            Ok(Outcome::Json(json!({"migrated": 0, "supported": false})))
        }
        other => Err(RpcError {
            code: ERR_METHOD_NOT_FOUND,
            message: format!("method not found: {other}"),
        }),
    }
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

async fn session_new(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let workspace = state.core.paths.workspace_dir();
    let cwd = params
        .get("cwd")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| workspace.display().to_string());
    let task_work_dir = params
        .get("task_work_dir")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| workspace.display().to_string());
    let host_kind = params
        .get("host_kind")
        .or_else(|| params.get("host"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let session = state
        .core
        .sessions
        .create(&cwd, &task_work_dir, host_kind)
        .map_err(|e| RpcError::internal(e.to_string()))?;
    Ok(Outcome::Json(json!({
        "session_id": session.meta.id,
        "protocol_version": app_core::PROTOCOL_VERSION,
        "host_kind": session.meta.host_kind,
        "cwd": session.meta.cwd,
    })))
}

async fn session_load(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let id = param_str(&params, "session_id")?;
    let session = state
        .core
        .sessions
        .get(&id)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({
        "session_id": session.meta.id,
        "title": session.meta.title,
        "host_kind": session.meta.host_kind,
        "document_name": session.meta.document_name,
        "provider_id": session.meta.provider_id,
        "model": session.meta.model,
        "created_at": session.meta.created_at,
        "updated_at": session.meta.updated_at,
        "messages": session.messages,
        "todos": session.todos,
        "activated_skills": session.activated_skills,
    })))
}

async fn session_list(state: Arc<AppState>) -> Result<Outcome, RpcError> {
    let sessions = state.core.sessions.list();
    Ok(Outcome::Json(json!({ "sessions": sessions })))
}

async fn session_prompt(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let session_id = param_str(&params, "session_id")?;
    let content = params
        .get("content")
        .map(content_text)
        .unwrap_or_default();
    if content.trim().is_empty() {
        return Err(RpcError::invalid("content must not be empty"));
    }
    // Ensure the session exists before starting the turn.
    state
        .core
        .sessions
        .get(&session_id)
        .map_err(|e| RpcError::invalid(e.to_string()))?;

    let turn_id = uuid::Uuid::new_v4().to_string();
    let context: Option<HostContext> = params
        .get("context")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok());
    let turn = TurnParams {
        session_id: session_id.clone(),
        turn_id: Some(turn_id.clone()),
        content,
        provider_id: params
            .get("provider")
            .and_then(|p| p.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .or_else(|| {
                params
                    .get("provider_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            }),
        model: params
            .get("provider")
            .and_then(|p| p.get("model").and_then(|v| v.as_str()))
            .or_else(|| params.get("model").and_then(|v| v.as_str()))
            .map(|s| s.to_string()),
        thinking: params.get("thinking").and_then(|v| v.as_bool()),
        context,
        skill: params.get("skill").and_then(|v| v.as_str()).map(|s| s.to_string()),
    };

    let state_for_task = state.clone();
    let (tx, rx) = mpsc::channel::<Bytes>(64);
    let id_value = json!(null);

    let _ = tx
        .send(sse::result(
            &id_value,
            json!({
                "turn_id": turn_id,
                "session_id": session_id,
                "protocol_version": app_core::PROTOCOL_VERSION,
            }),
        ))
        .await;

    tokio::spawn(async move {
        let runner = AgentRunner::new(state_for_task.core.clone());
        let (event_tx, mut event_rx) = mpsc::channel::<AgentEvent>(64);
        // Cancellation is driven by `session/cancel` through the task engine.
        let (_cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        // Bridge the engine's cancel signal: poll the session's tasks.
        let cancel_watch = {
            let core = state_for_task.core.clone();
            let sid = turn.session_id.clone();
            let (wtx, wrx) = tokio::sync::watch::channel(false);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    if *wtx.borrow() {
                        break;
                    }
                    if core.tasks.active_count() == 0 {
                        // No active task for this session -> nothing to cancel.
                        continue;
                    }
                    let snapshots = core.tasks.list();
                    let cancelled = snapshots.iter().any(|t| {
                        t.session_id == sid && t.state == task_engine::TaskState::Cancelled
                    });
                    if cancelled {
                        let _ = wtx.send(true);
                        break;
                    }
                }
            });
            let _ = cancel_rx;
            wrx
        };

        let run = runner.run_turn(turn, event_tx, cancel_watch);
        tokio::pin!(run);
        let mut seq = 0u64;
        let mut turn_result: Option<app_core::TurnResult> = None;

        loop {
            tokio::select! {
                event = event_rx.recv() => {
                    match event {
                        Some(event) => {
                            if let Some(update) = event_to_update(&event) {
                                let frame = sse::notification(
                                    "session/update",
                                    json!({
                                        "session_id": session_id,
                                        "turn_id": turn_id,
                                        "seq": seq,
                                        "update": update,
                                    }),
                                );
                                seq += 1;
                                if tx.send(frame).await.is_err() {
                                    break;
                                }
                            }
                        }
                        None => break,
                    }
                }
                result = &mut run => {
                    match result {
                        Ok(r) => turn_result = Some(r),
                        Err(e) => {
                            let frame = sse::notification("session/update", json!({
                                "session_id": session_id,
                                "turn_id": turn_id,
                                "seq": seq,
                                "update": {"type": "_error", "code": "turn_failed", "message": e.to_string()},
                            }));
                            let _ = tx.send(frame).await;
                        }
                    }
                    break;
                }
            }
        }

        let final_result = match turn_result {
            Some(r) => json!({
                "turn_id": r.turn_id,
                "stop_reason": r.stop_reason,
                "iterations": r.iterations,
                "assistant_text": r.assistant_text,
            }),
            None => json!({"turn_id": turn_id, "stop_reason": "failed"}),
        };
        let _ = tx.send(sse::result(&id_value, final_result)).await;
    });

    Ok(Outcome::Stream(ReceiverStream::new(rx)))
}

async fn session_cancel(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let id = param_str(&params, "session_id")?;
    let cancelled = state.core.tasks.cancel_session(&id);
    Ok(Outcome::Json(json!({ "cancelled": cancelled })))
}

async fn session_close(
    state: Arc<AppState>,
    params: Value,
    discard: bool,
) -> Result<Outcome, RpcError> {
    let id = param_str(&params, "session_id")?;
    state.core.tasks.cancel_session(&id);
    if discard {
        state
            .core
            .sessions
            .delete(&id)
            .map_err(|e| RpcError::internal(e.to_string()))?;
    } else {
        state
            .core
            .sessions
            .close(&id)
            .map_err(|e| RpcError::internal(e.to_string()))?;
    }
    Ok(Outcome::Json(json!({ "closed": true, "discarded": discard })))
}

async fn session_tool_result(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let tool_call_id = param_str(&params, "tool_call_id")?;
    let ok = params.get("ok").and_then(|v| v.as_bool()).unwrap_or(true);
    let output = params
        .get("output")
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    let accepted = state.core.broker.complete_tool(
        &tool_call_id,
        app_core::client_broker::ClientToolResult { ok, output },
    );
    Ok(Outcome::Json(json!({ "accepted": accepted })))
}

async fn session_action_result(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let session_id = param_str(&params, "session_id")?;
    let result: ActionResult = serde_json::from_value(params.clone())
        .map_err(|e| RpcError::invalid(format!("invalid action result: {e}")))?;
    state.core.audit.record_action(&session_id, &result);
    state.core.broker.complete_action(&result.plan_id, params);
    Ok(Outcome::Json(json!({ "recorded": true })))
}

async fn permission_response(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let correlation_id = param_str(&params, "correlation_id")?;
    let allow = params
        .get("allow")
        .and_then(|v| v.as_bool())
        .or_else(|| {
            params
                .get("type")
                .and_then(|v| v.as_str())
                .map(|t| t == "allow")
        })
        .unwrap_or(false);
    let accepted = state.core.broker.complete_permission(&correlation_id, allow);
    Ok(Outcome::Json(json!({ "accepted": accepted, "allow": allow })))
}

// ---------------------------------------------------------------------------
// Providers
// ---------------------------------------------------------------------------

async fn model_add(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let api_key = params.get("api_key").and_then(|v| v.as_str()).map(|s| s.to_string());
    let config = provider_from_params(&params)?;
    let added = state
        .core
        .providers
        .add(config, api_key)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({ "provider": added.id })))
}

async fn model_update(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let id = param_str(&params, "id")?;
    let existing = state
        .core
        .providers
        .get(&id)
        .ok_or_else(|| RpcError::invalid(format!("provider {id} not found")))?;
    let mut merged = existing.clone();
    if let Some(name) = params.get("name").and_then(|v| v.as_str()) {
        merged.name = name.to_string();
    }
    if let Some(base_url) = params.get("base_url").and_then(|v| v.as_str()) {
        merged.base_url = base_url.to_string();
    }
    if let Some(kind) = params.get("kind").and_then(|v| v.as_str()) {
        merged.kind = match kind {
            "openai" => model_router::ProviderKind::Openai,
            "ollama" => model_router::ProviderKind::Ollama,
            "mock" => model_router::ProviderKind::Mock,
            other => return Err(RpcError::invalid(format!("unknown provider kind {other}"))),
        };
    }
    if let Some(models) = params.get("models") {
        merged.models = serde_json::from_value(models.clone())
            .map_err(|e| RpcError::invalid(format!("invalid models: {e}")))?;
    }
    if let Some(default_model) = params.get("default_model").and_then(|v| v.as_str()) {
        merged.default_model = Some(default_model.to_string());
    }
    if let Some(enabled) = params.get("enabled").and_then(|v| v.as_bool()) {
        merged.enabled = enabled;
    }
    if let Some(secs) = params.get("timeout_secs").and_then(|v| v.as_u64()) {
        merged.timeout_secs = secs;
    }
    let api_key = params.get("api_key").and_then(|v| v.as_str()).map(|s| s.to_string());
    let clear_key = params.get("clear_key").and_then(|v| v.as_bool()).unwrap_or(false);
    state
        .core
        .providers
        .update(&id, merged, api_key, clear_key)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({ "updated": true })))
}

async fn model_remove(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let id = param_str(&params, "id")?;
    state
        .core
        .providers
        .remove(&id)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({ "removed": true })))
}

async fn model_toggle(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let provider_id = param_str(&params, "provider_id")?;
    let model = param_str(&params, "model")?;
    let enabled = params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
    state
        .core
        .providers
        .toggle_model(&provider_id, &model, enabled)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({ "toggled": true })))
}

async fn model_probe(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let config = provider_from_params(&params)?;
    let health = state
        .core
        .providers
        .probe(config)
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?;
    Ok(Outcome::Json(serde_json::to_value(health).unwrap_or_default()))
}

async fn model_health(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let id = param_str(&params, "id")?;
    let model = params.get("model").and_then(|v| v.as_str());
    let health = state
        .core
        .providers
        .health(&id, model)
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?;
    Ok(Outcome::Json(serde_json::to_value(health).unwrap_or_default()))
}

// ---------------------------------------------------------------------------
// Skills / settings / diagnostics
// ---------------------------------------------------------------------------

async fn skill_preview(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let path = param_str(&params, "path")?;
    let meta = state
        .core
        .skills
        .preview(std::path::Path::new(&path))
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(serde_json::to_value(meta).unwrap_or_default()))
}

async fn skill_import(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let path = param_str(&params, "path")?;
    let display_name = params.get("display_name").and_then(|v| v.as_str()).map(|s| s.to_string());
    let name = params.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
    let replace = params.get("replace").and_then(|v| v.as_bool()).unwrap_or(false);
    let meta = state
        .core
        .skills
        .import(std::path::Path::new(&path), display_name, name, replace)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({ "imported": true, "skill": meta })))
}

async fn skill_upload(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let filename = param_str(&params, "filename")?;
    let content = params
        .get("content_base64")
        .or_else(|| params.get("content"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError::invalid("missing `content_base64`"))?
        .to_string();
    let display_name = params
        .get("display_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let name = params.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
    let replace = params.get("replace").and_then(|v| v.as_bool()).unwrap_or(false);
    let meta = state
        .core
        .skills
        .import_upload(&filename, &content, display_name, name, replace)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({ "imported": true, "skill": meta })))
}

async fn skill_delete(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let name = param_str(&params, "name")?;
    state
        .core
        .skills
        .delete(&name)
        .map_err(|e| RpcError::invalid(e.to_string()))?;
    Ok(Outcome::Json(json!({ "deleted": true })))
}

async fn skill_toggle(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let name = param_str(&params, "name")?;
    let enabled = params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
    state
        .core
        .skills
        .set_enabled(&name, enabled)
        .map_err(|e| RpcError::internal(e.to_string()))?;
    Ok(Outcome::Json(json!({ "enabled": enabled })))
}

async fn settings_update(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let mut settings = state.core.settings();
    if let Some(v) = params.get("local_only").and_then(|v| v.as_bool()) {
        settings.local_only = v;
    }
    if let Some(v) = params.get("thinking").and_then(|v| v.as_bool()) {
        settings.thinking = v;
    }
    if let Some(v) = params.get("show_reasoning").and_then(|v| v.as_bool()) {
        settings.show_reasoning = v;
    }
    if let Some(v) = params.get("language").and_then(|v| v.as_str()) {
        settings.language = v.to_string();
    }
    if let Some(v) = params.get("provider_id").and_then(|v| v.as_str()) {
        settings.provider_id = if v.is_empty() { None } else { Some(v.to_string()) };
    }
    if let Some(v) = params.get("model").and_then(|v| v.as_str()) {
        settings.model = if v.is_empty() { None } else { Some(v.to_string()) };
    }
    if let Some(v) = params.get("max_context_bytes").and_then(|v| v.as_u64()) {
        settings.max_context_bytes = v as usize;
    }
    state
        .core
        .apply_settings(settings)
        .map_err(|e| RpcError::internal(e.to_string()))?;
    Ok(Outcome::Json(settings_view(&state)))
}

async fn diagnostics_logs(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let max_bytes = params
        .get("max_bytes")
        .and_then(|v| v.as_u64())
        .unwrap_or(64_000)
        .min(512_000) as usize;
    let lines = diagnostics::tail_logs(&state.core.paths.logs_dir(), max_bytes);
    Ok(Outcome::Json(json!({ "lines": lines })))
}

async fn workspace_file(state: Arc<AppState>, params: Value) -> Result<Outcome, RpcError> {
    let raw = param_str(&params, "path")?;
    let fences = state.core.fences();
    let candidate = if std::path::Path::new(&raw).is_absolute() {
        std::path::PathBuf::from(&raw)
    } else {
        fences
            .first()
            .cloned()
            .unwrap_or_else(|| state.core.paths.workspace_dir())
            .join(&raw)
    };
    if !state.core.paths.is_under(&candidate, &fences) {
        return Err(RpcError::invalid("path is outside the workspace fence"));
    }
    let meta = std::fs::metadata(&candidate)
        .map_err(|e| RpcError::invalid(format!("stat failed: {e}")))?;
    let mut out = json!({
        "path": candidate.display().to_string(),
        "size": meta.len(),
        "is_dir": meta.is_dir(),
    });
    if meta.is_file() && meta.len() <= 512 * 1024 {
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            out["content"] = json!(text);
        }
    }
    Ok(Outcome::Json(out))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn param_str(params: &Value, key: &str) -> Result<String, RpcError> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| RpcError::invalid(format!("missing field `{key}`")))
}

fn content_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(|t| t.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| item.as_str().map(|s| s.to_string()))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    }
}

fn provider_from_params(params: &Value) -> Result<model_router::ProviderConfig, RpcError> {
    let kind = params
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("openai");
    let kind = match kind {
        "openai" | "openai-compatible" => model_router::ProviderKind::Openai,
        "ollama" => model_router::ProviderKind::Ollama,
        "mock" => model_router::ProviderKind::Mock,
        other => return Err(RpcError::invalid(format!("unknown provider kind {other}"))),
    };
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("未命名")
        .to_string();
    let base_url = params
        .get("base_url")
        .and_then(|v| v.as_str())
        .unwrap_or(if kind == model_router::ProviderKind::Mock {
            "mock://local"
        } else {
            ""
        })
        .to_string();
    let models = params
        .get("models")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    Ok(model_router::ProviderConfig {
        id: params
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        name,
        kind,
        base_url,
        models,
        default_model: params
            .get("default_model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        api_key_ref: None,
        api_key: None,
        headers: params
            .get("headers")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default(),
        timeout_secs: params.get("timeout_secs").and_then(|v| v.as_u64()).unwrap_or(180),
        enabled: params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
    })
}

fn settings_view(state: &AppState) -> Value {
    let settings = state.core.settings();
    let gateway = state.core.gateway();
    json!({
        "settings": settings,
        "local_only": state.core.policy().local_only,
        "permission_mode": gateway.permissions.mode,
        "max_context_bytes": state.core.policy().max_context_bytes,
        "workspace": state.core.paths.workspace_dir().display().to_string(),
        "allowed_roots": state.core.fences().iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
    })
}

fn status_view(state: &AppState) -> Value {
    let (tools, perms, actions) = state.core.broker.pending_counts();
    json!({
        "ok": true,
        "version": state.core.version,
        "protocol_version": app_core::PROTOCOL_VERSION,
        "pid": std::process::id(),
        "port": state.port.load(std::sync::atomic::Ordering::Relaxed),
        "uptime_secs": state.started.elapsed().as_secs(),
        "sessions": state.core.sessions.count(),
        "active_turns": state.core.tasks.active_count(),
        "providers": state.core.providers.list().len(),
        "pending_client_tools": tools,
        "pending_permissions": perms,
        "pending_actions": actions,
        "local_only": state.core.policy().local_only,
        "permission_mode": state.core.gateway().permissions.mode,
        "data_dir": state.core.paths.agent_dir.display().to_string(),
        "log_dir": state.core.paths.logs_dir().display().to_string(),
        "auth": "none (login removed)",
    })
}

fn report_view(state: &AppState) -> Value {
    let notes = vec![
        "login/auth removed: no /auth/* endpoints, no device identity, no cloud registry".into(),
        format!("web_root: {:?}", state.web_root.read().as_ref().map(|p| p.display().to_string())),
    ];
    json!({
        "generated_at": chrono::Utc::now(),
        "status": status_view(state),
        "settings": settings_view(state),
        "notes": notes,
    })
}

fn event_to_update(event: &AgentEvent) -> Option<Value> {
    match event {
        AgentEvent::TurnStarted { .. } => Some(json!({"type": "_turn_started"})),
        AgentEvent::TextDelta { text } => Some(json!({
            "type": "agent_message_chunk",
            "content": {"type": "text", "text": text},
            "text": text,
        })),
        AgentEvent::ThoughtDelta { text } => Some(json!({
            "type": "agent_thought_chunk",
            "content": {"type": "text", "text": text},
        })),
        AgentEvent::ToolCall { tool_call_id, tool_name, input } => Some(json!({
            "type": "tool_call",
            "tool_call_id": tool_call_id,
            "tool_name": tool_name,
            "input": input,
            "status": "running",
        })),
        AgentEvent::ToolResult { tool_call_id, tool_name, status, output, duration_ms } => Some(json!({
            "type": "tool_call_update",
            "tool_call_id": tool_call_id,
            "tool_name": tool_name,
            "status": status,
            "output": output,
            "duration_ms": duration_ms,
        })),
        AgentEvent::ClientToolRequest { tool_call_id, tool_name, input, timeout_secs } => Some(json!({
            "type": "tool_call",
            "tool_call_id": tool_call_id,
            "tool_name": tool_name,
            "input": input,
            "status": "requires_client",
            "timeout_secs": timeout_secs,
        })),
        AgentEvent::PermissionRequest { correlation_id, kind, message, timeout_secs } => Some(json!({
            "type": "permission_request",
            "correlation_id": correlation_id,
            "kind": kind,
            "message": message,
            "timeout_secs": timeout_secs,
        })),
        AgentEvent::ActionPlan { plan_id, plan, preview } => Some(json!({
            "type": "action_plan",
            "plan_id": plan_id,
            "plan": plan,
            "preview": preview,
        })),
        AgentEvent::Todos { items } => Some(json!({"type": "todos", "items": items})),
        AgentEvent::TurnFinished { stop_reason, assistant_text, iterations, .. } => Some(json!({
            "type": "_turn_finished",
            "stop_reason": stop_reason,
            "assistant_text": assistant_text,
            "iterations": iterations,
        })),
        AgentEvent::Error { code, message } => Some(json!({
            "type": "_error",
            "code": code,
            "message": message,
        })),
    }
}

/// Validate an action plan posted over REST.
pub fn validate_plan(plan: ActionPlan) -> Result<Value, Vec<action_plan::ValidationIssue>> {
    plan.validate(Limits::default()).map(|preview| {
        json!({
            "ok": true,
            "plan_id": preview.plan_id,
            "preview": preview,
        })
    })
}