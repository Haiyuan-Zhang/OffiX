//! Loopback HTTP API for the local agent.
//!
//! Two surfaces:
//! * `POST /interact`  - JSON-RPC 2.0 (ACP-style) used by the office add-ins.
//!   Streaming methods answer with `text/event-stream` frames.
//! * `/v1/*`           - small REST surface for bootstrap, health, action
//!   validation and audit.
//!
//! There is deliberately **no login/auth surface**: no `/auth/*`, no device
//! identity, no cloud registry. The only credential is a per-run local token
//! written to the data directory and handed to same-origin add-in pages via
//! `/v1/bootstrap`.

pub mod http;
pub mod rpc;
pub mod sse;

use anyhow::Result;
use app_core::Core;
use parking_lot::RwLock;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicU64};
use std::sync::Arc;
use std::time::Instant;

pub struct AppState {
    pub core: Arc<Core>,
    pub token: String,
    pub port: AtomicU16,
    pub started: Instant,
    pub requests: AtomicU64,
    pub web_root: RwLock<Option<PathBuf>>,
}

impl AppState {
    pub fn new(core: Arc<Core>, token: String) -> Self {
        Self {
            core,
            token,
            port: AtomicU16::new(0),
            started: Instant::now(),
            requests: AtomicU64::new(0),
            web_root: RwLock::new(None),
        }
    }
}

/// Generate a fresh per-run token (32 bytes, URL-safe base64).
pub fn generate_token() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Try to bind the configured port, then the port-file candidates, then 0
/// (kernel-assigned). Returns the listener and the resolved address.
pub async fn bind_listener(
    bind: &str,
    preferred: &[u16],
) -> Result<(tokio::net::TcpListener, SocketAddr)> {
    let mut last_err = None;
    for port in preferred {
        let addr: SocketAddr = match format!("{bind}:{port}").parse() {
            Ok(a) => a,
            Err(e) => return Err(anyhow::anyhow!("invalid bind address {bind}:{port}: {e}")),
        };
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                let local = listener.local_addr()?;
                return Ok((listener, local));
            }
            Err(e) => {
                last_err = Some(anyhow::anyhow!("{addr}: {e}"));
            }
        }
    }
    let addr: SocketAddr = format!("{bind}:0").parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| {
        anyhow::anyhow!(
            "could not bind {bind}: {e}{}",
            last_err.map(|e| format!(" (previous: {e})")).unwrap_or_default()
        )
    })?;
    let local = listener.local_addr()?;
    Ok((listener, local))
}