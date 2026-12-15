//! Provider registry: non-secret configuration on disk, secrets in the
//! credential store, plus the egress check before any request leaves the box.

use crate::config::{GatewayConfig, Settings};
use crate::privacy_policy::EgressDecision;
use anyhow::{anyhow, Context, Result};
use model_router::{Provider, ProviderConfig, ProviderHealth, ProviderKind, ModelInfo};
use parking_lot::RwLock;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct ProviderView {
    pub config: ProviderConfig,
    pub has_api_key: bool,
}

pub struct ProviderStore {
    path: PathBuf,
    providers: RwLock<Vec<ProviderConfig>>,
    credentials: credential_store::CredentialStore,
    settings: RwLock<Settings>,
    settings_path: PathBuf,
    gateway: RwLock<GatewayConfig>,
}

impl ProviderStore {
    pub fn load(
        path: PathBuf,
        credentials: credential_store::CredentialStore,
        settings_path: PathBuf,
        gateway: GatewayConfig,
    ) -> Result<Self> {
        let providers = if path.exists() {
            let text = std::fs::read_to_string(&path)?;
            serde_json::from_str::<Vec<ProviderConfig>>(&text).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "providers.json parse failed, starting empty");
                Vec::new()
            })
        } else {
            Vec::new()
        };
        let settings = Settings::load(&settings_path);
        Ok(Self {
            path,
            providers: RwLock::new(providers),
            credentials,
            settings: RwLock::new(settings),
            settings_path,
            gateway: RwLock::new(gateway),
        })
    }

    pub fn gateway(&self) -> GatewayConfig {
        self.gateway.read().clone()
    }

    pub fn set_gateway(&self, gateway: GatewayConfig) {
        *self.gateway.write() = gateway;
    }

    pub fn credentials(&self) -> &credential_store::CredentialStore {
        &self.credentials
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().clone()
    }

    pub fn save_settings(&self, settings: Settings) -> Result<()> {
        settings.save(&self.settings_path)?;
        *self.settings.write() = settings;
        Ok(())
    }

    fn persist(&self) -> Result<()> {
        let providers = self.providers.read().clone();
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&providers)?)?;
        std::fs::rename(tmp, &self.path)?;
        Ok(())
    }

    pub fn list(&self) -> Vec<ProviderView> {
        self.providers
            .read()
            .iter()
            .map(|config| {
                let has = self.has_key(config);
                ProviderView {
                    config: config.clone(),
                    has_api_key: has,
                }
            })
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<ProviderConfig> {
        self.providers.read().iter().find(|p| p.id == id).cloned()
    }

    fn key_ref(config: &ProviderConfig) -> String {
        config
            .api_key_ref
            .clone()
            .unwrap_or_else(|| format!("{}.api_key", config.id))
    }

    fn has_key(&self, config: &ProviderConfig) -> bool {
        self.credentials
            .get(&Self::key_ref(config))
            .ok()
            .flatten()
            .map(|k| !k.is_empty())
            .unwrap_or(false)
    }

    pub fn add(&self, mut config: ProviderConfig, api_key: Option<String>) -> Result<ProviderConfig> {
        if config.id.trim().is_empty() {
            config.id = slugify(&config.name);
        }
        if config.id.trim().is_empty() {
            return Err(anyhow!("provider id must not be empty"));
        }
        if self.get(&config.id).is_some() {
            return Err(anyhow!("provider {} already exists", config.id));
        }
        validate_base_url(&config)?;
        if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
            self.credentials.set(&Self::key_ref(&config), key.trim())?;
        }
        self.providers.write().push(config.clone());
        self.persist()?;
        Ok(config)
    }

    pub fn update(
        &self,
        id: &str,
        mut patch: ProviderConfig,
        api_key: Option<String>,
        clear_key: bool,
    ) -> Result<ProviderConfig> {
        validate_base_url(&patch)?;
        {
            let mut guard = self.providers.write();
            let slot = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| anyhow!("provider {id} not found"))?;
            patch.id = id.to_string();
            *slot = patch.clone();
        }
        let key_ref = Self::key_ref(&patch);
        if clear_key {
            self.credentials.delete(&key_ref)?;
        } else if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
            self.credentials.set(&key_ref, key.trim())?;
        }
        self.persist()?;
        Ok(patch)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let removed = {
            let mut guard = self.providers.write();
            let before = guard.len();
            guard.retain(|p| p.id != id);
            before != guard.len()
        };
        if !removed {
            return Err(anyhow!("provider {id} not found"));
        }
        let _ = self.credentials.delete(&format!("{id}.api_key"));
        self.persist()?;
        Ok(())
    }

    pub fn toggle_model(&self, provider_id: &str, model: &str, enabled: bool) -> Result<()> {
        {
            let mut guard = self.providers.write();
            let provider = guard
                .iter_mut()
                .find(|p| p.id == provider_id)
                .ok_or_else(|| anyhow!("provider {provider_id} not found"))?;
            if let Some(m) = provider.models.iter_mut().find(|m| m.id == model) {
                m.enabled = enabled;
            } else {
                provider.models.push(ModelInfo {
                    id: model.to_string(),
                    display_name: None,
                    context_window: None,
                    enabled,
                });
            }
        }
        self.persist()
    }

    /// Build a provider client, enforcing the egress policy first.
    pub fn build_provider(&self, id: &str) -> Result<Box<dyn Provider>> {
        let config = self
            .get(id)
            .ok_or_else(|| anyhow!("provider {id} not found"))?;
        self.build_provider_with(config)
    }

    pub fn build_provider_with(&self, config: ProviderConfig) -> Result<Box<dyn Provider>> {
        if !config.enabled {
            return Err(anyhow!("provider {} is disabled", config.id));
        }
        if config.kind != ProviderKind::Mock {
            match self.gateway().privacy_policy().check_egress(&config.base_url) {
                EgressDecision::Allow => {}
                EgressDecision::Deny(reason) => return Err(anyhow!(reason)),
            }
        }
        let key = if config.kind == ProviderKind::Mock {
            None
        } else {
            self.credentials.get(&Self::key_ref(&config))?
        };
        model_router::build(&config, key)
    }

    pub async fn probe(&self, config: ProviderConfig) -> Result<ProviderHealth> {
        let provider = self.build_provider_with(config)?;
        provider.health().await
    }

    pub async fn health(&self, id: &str, model: Option<&str>) -> Result<ProviderHealth> {
        let mut config = self
            .get(id)
            .ok_or_else(|| anyhow!("provider {id} not found"))?;
        if let Some(model) = model {
            config.default_model = Some(model.to_string());
        }
        let provider = self.build_provider_with(config)?;
        provider.health().await
    }

    /// Resolve `(provider_id, model)` from an explicit request, falling back to
    /// the persisted settings and finally the first enabled provider.
    pub fn resolve_default(&self) -> Option<(String, String)> {
        let settings = self.settings();
        let providers = self.providers.read();
        if let Some(id) = settings.provider_id {
            if let Some(p) = providers.iter().find(|p| p.id == id && p.enabled) {
                if let Some(model) = settings.model.clone().or_else(|| p.default_model.clone()) {
                    return Some((p.id.clone(), model));
                }
                if let Some(model) = p.models.iter().find(|m| m.enabled).map(|m| m.id.clone()) {
                    return Some((p.id.clone(), model));
                }
            }
        }
        for p in providers.iter().filter(|p| p.enabled) {
            if let Some(model) = p
                .default_model
                .clone()
                .or_else(|| p.models.iter().find(|m| m.enabled).map(|m| m.id.clone()))
            {
                return Some((p.id.clone(), model));
            }
        }
        None
    }

    pub fn public_providers(&self) -> Vec<serde_json::Value> {
        self.list()
            .into_iter()
            .map(|v| {
                serde_json::json!({
                    "id": v.config.id,
                    "name": v.config.name,
                    "kind": v.config.kind.as_str(),
                    "base_url": v.config.base_url,
                    "models": v.config.models,
                    "default_model": v.config.default_model,
                    "enabled": v.config.enabled,
                    "has_api_key": v.has_api_key,
                })
            })
            .collect()
    }
}

fn validate_base_url(config: &ProviderConfig) -> Result<()> {
    if config.kind == ProviderKind::Mock {
        return Ok(());
    }
    let url = config.base_url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(anyhow!("base_url must start with http:// or https://"));
    }
    Ok(())
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

#[allow(dead_code)]
pub async fn probe_endpoint(
    kind: ProviderKind,
    base_url: &str,
    api_key: Option<String>,
) -> Result<ProviderHealth> {
    let config = ProviderConfig {
        id: "probe".into(),
        name: "probe".into(),
        kind,
        base_url: base_url.to_string(),
        models: vec![],
        default_model: None,
        api_key_ref: None,
        headers: Default::default(),
        timeout_secs: 15,
        enabled: true,
    };
    let provider = model_router::build(&config, api_key)
        .with_context(|| "build probe provider")?;
    provider.health().await
}

#[allow(dead_code)]
pub type SharedProviders = Arc<ProviderStore>;