//! Shared application state for the local agent.

use crate::audit::AuditLog;
use crate::client_broker::ClientToolBroker;
use crate::config::{GatewayConfig, Settings};
use crate::paths::Paths;
use crate::providers::ProviderStore;
use crate::session::SessionStore;
use crate::skills::SkillStore;
use crate::tools::ToolRegistry;
use anyhow::Result;
use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use privacy_policy::Policy;
use std::path::PathBuf;
use std::sync::Arc;
use task_engine::TaskEngine;

pub struct Core {
    pub paths: Paths,
    gateway: RwLock<GatewayConfig>,
    pub providers: Arc<ProviderStore>,
    pub sessions: Arc<SessionStore>,
    pub skills: Arc<SkillStore>,
    pub tools: ToolRegistry,
    pub tasks: TaskEngine,
    pub broker: ClientToolBroker,
    pub audit: AuditLog,
    pub version: String,
    pub started_at: DateTime<Utc>,
}

impl Core {
    pub fn boot(paths: Paths) -> Result<Arc<Self>> {
        paths.ensure()?;
        let (gateway, warning) = GatewayConfig::load_or_default(&paths.gateway_yaml());
        if let Some(w) = warning {
            tracing::warn!("{w}");
        }
        diagnostics::init(&paths.logs_dir(), &gateway.logging)?;

        let credentials = credential_store::CredentialStore::new(paths.credentials_dir())?;
        let providers = Arc::new(ProviderStore::load(
            paths.providers_json(),
            credentials,
            paths.settings_json(),
            gateway.clone(),
        )?);
        let sessions = Arc::new(SessionStore::new(paths.clone()));
        let skills = Arc::new(SkillStore::new(paths.skills_dir())?);
        let audit = AuditLog::new(paths.audit_dir());
        let tools = ToolRegistry::new();

        // Seed a mock provider on first run so the product is usable offline.
        if providers.list().is_empty() {
            let _ = providers.add(
                model_router::ProviderConfig {
                    id: "mock".into(),
                    name: "本地模拟模型".into(),
                    kind: model_router::ProviderKind::Mock,
                    base_url: "mock://local".into(),
                    models: vec![model_router::ModelInfo {
                        id: "mock-1".into(),
                        display_name: Some("Mock Model".into()),
                        context_window: Some(8192),
                        enabled: true,
                    }],
                    default_model: Some("mock-1".into()),
                    api_key_ref: None,
                    headers: Default::default(),
                    timeout_secs: 5,
                    enabled: true,
                },
                None,
            );
        }

        Ok(Arc::new(Self {
            paths,
            gateway: RwLock::new(gateway),
            providers,
            sessions,
            skills,
            tools,
            tasks: TaskEngine::new(),
            broker: ClientToolBroker::new(),
            audit,
            version: env!("CARGO_PKG_VERSION").to_string(),
            started_at: Utc::now(),
        }))
    }

    pub fn gateway(&self) -> GatewayConfig {
        self.gateway.read().clone()
    }

    pub fn set_gateway(&self, config: GatewayConfig) {
        self.providers.set_gateway(config.clone());
        *self.gateway.write() = config;
    }

    pub fn policy(&self) -> Policy {
        let settings = self.providers.settings();
        let mut policy = self.gateway().privacy_policy();
        if settings.local_only {
            policy.local_only = true;
        }
        if settings.max_context_bytes > 0 {
            policy.max_context_bytes = settings.max_context_bytes;
        }
        policy
    }

    pub fn fences(&self) -> Vec<PathBuf> {
        self.paths.fences(&self.gateway().allowed_roots())
    }

    pub fn settings(&self) -> Settings {
        self.providers.settings()
    }

    pub fn apply_settings(&self, settings: Settings) -> Result<()> {
        self.providers.save_settings(settings)
    }

    pub fn active_port(&self) -> u16 {
        std::fs::read_to_string(self.paths.active_port())
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    pub fn web_root(&self, fallback: Option<PathBuf>) -> Option<PathBuf> {
        if let Some(dir) = self.gateway().http.web_root {
            return Some(PathBuf::from(dir));
        }
        fallback.filter(|p| p.exists())
    }
}