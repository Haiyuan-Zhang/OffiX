//! `officeai-agent` - the cross-platform, login-free Office AI local agent.
//!
//! Usage:
//!   officeai-agent [--root <dir>] [--http-port <n>] [--web-root <dir>] [--headless]
//!
//! On start it binds a loopback HTTP server, writes the port files used by the
//! WPS/Office add-ins, serves the add-in bundle under `/officeai-wps/` and
//! exposes `POST /interact` (JSON-RPC + SSE).

use anyhow::{Context, Result};
use app_core::{Core, Paths};
use local_api::{bind_listener, AppState};
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse()?;
    let paths = match args.root {
        Some(root) => Paths::from_agent_dir(root.clone(), root.join("agent")),
        None => Paths::resolve()?,
    };
    paths.ensure()?;

    let core = Core::boot(paths.clone())?;
    let gateway = core.gateway();
    tracing::info!(
        version = core.version,
        data_dir = %paths.agent_dir.display(),
        bind = %gateway.http.bind,
        "officeai-agent starting (login-free build)"
    );

    let token = local_api::generate_token();
    std::fs::write(paths.agent_dir.join("agent.token"), &token)?;
    restrict(&paths.agent_dir.join("agent.token"));

    let state = Arc::new(AppState::new(core.clone(), token.clone()));

    // Resolve the add-in web root: CLI flag > gateway.yaml > bundled dirs.
    let web_root = args
        .web_root
        .clone()
        .or_else(|| core.gateway().http.web_root.map(PathBuf::from))
        .or_else(discover_web_root);
    if let Some(root) = &web_root {
        if root.exists() {
            *state.web_root.write() = Some(root.clone());
            tracing::info!(web_root = %root.display(), "serving add-in bundle");
        } else {
            tracing::warn!(web_root = %root.display(), "web root does not exist");
        }
    } else {
        tracing::warn!("no add-in bundle found; /officeai-wps/ will 404");
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        if let Some(root) = web_root.as_ref() {
            if !root.starts_with(&exe_dir) {
                tracing::debug!(exe_dir = %exe_dir.display(), "web root is not next to the binary");
            }
        }
    }

    // Candidate ports: CLI > gateway.yaml > port file, then kernel-assigned.
    let mut candidates: Vec<u16> = Vec::new();
    if let Some(port) = args.http_port.or(core.gateway().http.port) {
        candidates.push(port);
    }
    if let Ok(text) = std::fs::read_to_string(paths.port_dat()) {
        for part in text.split(',') {
            if let Ok(p) = part.trim().parse::<u16>() {
                if p != 0 && !candidates.contains(&p) {
                    candidates.push(p);
                }
            }
        }
    }

    let bind = core.gateway().http.bind.clone();
    if !gateway.is_loopback_bind() && token.is_empty() {
        anyhow::bail!("refusing to bind {bind} without a token");
    }
    let (listener, addr) = bind_listener(&bind, &candidates).await?;
    let port = addr.port();
    state
        .port
        .store(port, std::sync::atomic::Ordering::Relaxed);

    // Persist the port for the add-in installers / repair tool.
    std::fs::write(paths.active_port(), format!("{port}\n"))?;
    std::fs::write(paths.port_dat(), format!("{port}\n"))?;

    println!(
        "{}",
        serde_json::json!({
            "event": "listening",
            "version": core.version,
            "bind": bind,
            "port": port,
            "token": token,
            "data_dir": paths.agent_dir.display().to_string(),
            "web_root": state.web_root.read().as_ref().map(|p| p.display().to_string()),
            "login": "removed",
        })
    );
    println!("OFFICEAI_AGENT_LISTENING http://{bind}:{port}");

    let app = local_api::http::router(state);
    let server = axum::serve(listener, app).with_graceful_shutdown(shutdown_signal());
    if let Err(e) = server.await {
        tracing::error!(error = %e, "server exited");
        return Err(anyhow::anyhow!("server error: {e}"));
    }
    tracing::info!("officeai-agent stopped");
    Ok(())
}

#[derive(Default)]
struct Args {
    root: Option<PathBuf>,
    http_port: Option<u16>,
    web_root: Option<PathBuf>,
    #[allow(dead_code)]
    headless: bool,
}

impl Args {
    fn parse() -> Result<Self> {
        let mut args = Args::default();
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--root" | "--data-root" => {
                    args.root = Some(PathBuf::from(
                        it.next().context("--root requires a path")?,
                    ));
                }
                "--http-port" | "--port" => {
                    args.http_port = Some(
                        it.next()
                            .context("--http-port requires a number")?
                            .parse()
                            .context("invalid port")?,
                    );
                }
                "--web-root" => {
                    args.web_root = Some(PathBuf::from(
                        it.next().context("--web-root requires a path")?,
                    ));
                }
                "--headless" => args.headless = true,
                "--version" | "-V" => {
                    println!("officeai-agent {}", app_core::VERSION);
                    std::process::exit(0);
                }
                "--help" | "-h" => {
                    println!(
                        "officeai-agent {}\n\n\
                         --root <dir>       数据根目录（默认 ~/.officeai/local）\n\
                         --http-port <n>    固定端口（默认读端口文件/随机）\n\
                         --web-root <dir>   插件前端目录（默认自动发现 addins/wps）\n\
                         --headless         不打开任何窗口（默认行为）",
                        app_core::VERSION
                    );
                    std::process::exit(0);
                }
                other => tracing::warn!("ignoring unknown argument {other}"),
            }
        }
        Ok(args)
    }
}

/// Look for the add-in bundle next to the binary or in the dev tree.
fn discover_web_root() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("addins/wps"));
            candidates.push(dir.join("../../addins/wps"));
            candidates.push(dir.join("../share/officeai/addins/wps"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("addins/wps"));
    }
    candidates.into_iter().find(|p| p.join("pages/sidebar/index.html").exists())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}

fn restrict(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o600);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}