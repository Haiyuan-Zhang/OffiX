//! Axum router: JSON-RPC `/interact`, `/v1/*` REST, static add-in hosting.

use crate::rpc::{self, Outcome, RpcError};
use crate::sse;
use crate::AppState;
use action_plan::ActionPlan;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::sync::Arc;
use tower_http::services::{ServeDir, ServeFile};

pub fn router(state: Arc<AppState>) -> Router {
    let web_root = state.web_root.read().clone();

    let mut router = Router::new()
        .route("/interact", post(interact))
        .route("/v1/health", get(health))
        .route("/v1/bootstrap", get(bootstrap))
        .route("/v1/providers", get(providers))
        .route("/v1/actions/validate", post(validate_action))
        .route("/v1/actions/audit", post(audit_action))
        .route("/v1/diagnostics/report", get(report));

    if let Some(root) = web_root {
        let index = root.join("pages/sidebar/index.html");
        let serve = ServeDir::new(root.clone()).not_found_service(ServeFile::new(index));
        router = router
            .route(
                "/",
                get(|| async { axum::response::Redirect::permanent("/officeai-wps/pages/sidebar/index.html") }),
            )
            .nest_service("/officeai-wps", serve);
    }

    router
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            |state: State<Arc<AppState>>, req: Request, next: Next| async move {
                cors_and_limits(state, req, next).await
            },
        ))
        .with_state(state)
}

/// Origin allow-list + CORS headers + request counter.
async fn cors_and_limits(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    use std::sync::atomic::Ordering;
    state.requests.fetch_add(1, Ordering::Relaxed);

    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let allowed = origin_allowed(&state, origin.as_deref());

    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        if let Some(origin) = origin.as_deref().filter(|_| allowed) {
            apply_cors(resp.headers_mut(), origin);
        }
        return resp;
    }

    if origin.is_some() && !allowed {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "origin not allowed"})),
        )
            .into_response();
    }

    let mut resp = next.run(req).await;
    if let Some(origin) = origin.as_deref().filter(|_| allowed) {
        apply_cors(resp.headers_mut(), origin);
    }
    resp
}

fn apply_cors(headers: &mut HeaderMap, origin: &str) {
    if let Ok(v) = origin.parse() {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        header::HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        header::HeaderValue::from_static(
            "content-type, authorization, x-agent-token, x-terminal, x-host-kind, x-wps-version",
        ),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        header::HeaderValue::from_static("600"),
    );
}

fn origin_allowed(state: &AppState, origin: Option<&str>) -> bool {
    let Some(origin) = origin else {
        // Non-browser clients (curl, tests, WPS webview without Origin).
        return true;
    };
    let port = state.port.load(std::sync::atomic::Ordering::Relaxed);
    let same_origin = [
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
        format!("http://[::1]:{port}"),
    ];
    if same_origin.iter().any(|o| o == origin) {
        return true;
    }
    // WPS / Office webviews sometimes report a custom scheme origin.
    if origin.starts_with("wps://") || origin.starts_with("office://") || origin == "null" {
        return true;
    }
    state
        .core
        .gateway()
        .http
        .cors_origins
        .iter()
        .any(|o| o == origin)
}

fn token_ok(state: &AppState, headers: &HeaderMap) -> bool {
    if let Some(token) = headers.get("x-agent-token").and_then(|v| v.to_str().ok()) {
        if constant_eq(token, &state.token) {
            return true;
        }
    }
    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(rest) = auth.strip_prefix("Bearer ") {
            if constant_eq(rest.trim(), &state.token) {
                return true;
            }
        }
    }
    false
}

fn constant_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn interact(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Bytes) -> Response {
    if !token_ok(&state, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "missing or invalid local agent token; call /v1/bootstrap first"})),
        )
            .into_response();
    }
    let value: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return sse_response(futures_util::stream::once(async move {
                Bytes::from(format!(
                    "data: {}\n\n",
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("parse error: {e}")}})
                ))
            }))
        }
    };
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let method = value
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let params = value.get("params").cloned().unwrap_or(json!({}));
    if method.is_empty() {
        return sse_response(futures_util::stream::once(async move {
            Bytes::from(format!(
                "data: {}\n\n",
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32600,"message":"missing method"}})
            ))
        }));
    }

    match rpc::dispatch(state, &method, params).await {
        Ok(Outcome::Json(mut result)) => {
            if let Some(obj) = result.as_object_mut() {
                if obj.contains_key("error") {
                    obj.insert("id".into(), id);
                } else {
                    result = json!({"jsonrpc":"2.0","id":id,"result":result});
                }
            }
            sse_response(futures_util::stream::once(async move {
                sse::frame(&result)
            }))
        }
        Ok(Outcome::Stream(rx)) => sse_response(rx.map(|b| b)),
        Err(RpcError { code, message }) => sse_response(futures_util::stream::once(async move {
            sse::error(&id, code, &message, None)
        })),
    }
}

fn sse_response<S>(stream: S) -> Response
where
    S: futures_util::Stream<Item = Bytes> + Send + 'static,
{
    let body = Body::from_stream(stream.map(Ok::<Bytes, std::io::Error>));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache, no-transform")
        .header("X-Accel-Buffering", "no")
        .body(body)
        .unwrap()
}

async fn health(State(state): State<Arc<AppState>>) -> Response {
    Json(rpc::dispatch(state, "diagnostics/status", json!({}))
        .await
        .ok()
        .and_then(|o| match o {
            Outcome::Json(v) => Some(v),
            _ => None,
        })
        .unwrap_or_else(|| json!({"ok": true})))
    .into_response()
}

#[derive(serde::Deserialize)]
struct BootstrapQuery {
    #[serde(default)]
    token: Option<String>,
}

/// Hand out the per-run token to same-origin add-in pages.
///
/// Security: loopback bind + origin allow-list. No login, no cookie.
async fn bootstrap(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(query): axum::extract::Query<BootstrapQuery>,
) -> Response {
    let port = state.port.load(std::sync::atomic::Ordering::Relaxed);
    Json(json!({
        "token": state.token,
        "port": port,
        "version": state.core.version,
        "protocol_version": app_core::PROTOCOL_VERSION,
        "auth": "none",
        "local_only": state.core.policy().local_only,
        "hosts": ["wps-writer","wps-spreadsheet","wps-presentation","ms-word","ms-excel","ms-powerpoint"],
        "workspace": state.core.paths.workspace_dir().display().to_string(),
        "echo": query.token,
    }))
    .into_response()
}

async fn providers(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if !token_ok(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({"providers": state.core.providers.public_providers()})).into_response()
}

async fn validate_action(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(plan): Json<ActionPlan>,
) -> Response {
    if !token_ok(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match rpc::validate_plan(plan) {
        Ok(v) => Json(v).into_response(),
        Err(issues) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"ok": false, "issues": issues})),
        )
            .into_response(),
    }
}

async fn audit_action(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut params): Json<Value>,
) -> Response {
    if !token_ok(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(session_id) = params
        .get("session_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let result: action_plan::ActionResult = match serde_json::from_value(params.clone()) {
        Ok(r) => r,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(json!({"error": e.to_string()}))).into_response()
        }
    };
    state.core.audit.record_action(&session_id, &result);
    params["recorded"] = json!(true);
    Json(params).into_response()
}

async fn report(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if !token_ok(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match rpc::dispatch(state, "diagnostics/report", json!({})).await {
        Ok(Outcome::Json(v)) => Json(v).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}