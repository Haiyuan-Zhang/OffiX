//! Gateway and agent configuration.
//!
//! The file format follows the reference distribution's `gateway.yaml`
//! (http / logging / pool / agentLoop / workspace sections) so an existing
//! deployment keeps working, with new sections for the login-free build:
//! `privacy` and `providers`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct GatewayConfig {
    pub http: HttpConfig,
    pub logging: crate::diagnostics_config::LoggingConfig,
    pub pool: PoolConfig,
    pub agent_loop: AgentLoopConfig,
    pub runtime: RuntimeConfig,
    pub workspace: WorkspaceConfig,
    pub permissions: PermissionsConfig,
    pub privacy: PrivacyConfig,
    pub skills: SkillsConfig,
    pub update: UpdateConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpConfig {
    /// Loopback by default. `0.0.0.0` is only accepted with an explicit token.
    pub bind: String,
    pub body_limit_bytes: usize,
    /// Directory served under `/officeai-wps/`. Empty = fall back to the
    /// bundled `addins/wps` directory next to the executable.
    pub web_root: Option<String>,
    /// Optional fixed port; otherwise the port file is used, then a random
    /// free port.
    pub port: Option<u16>,
    /// Extra origins allowed by CORS (same-origin is always allowed).
    pub cors_origins: Vec<String>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".into(),
            body_limit_bytes: 8 * 1024 * 1024,
            web_root: None,
            port: None,
            cors_origins: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PoolConfig {
    pub warm_spares: usize,
    pub max_processes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentLoopConfig {
    pub max_iterations: u32,
    pub confirmation_timeout_ms: u64,
    pub show_reasoning: bool,
    pub show_token_usage: bool,
}

impl Default for AgentLoopConfig {
    fn default() -> Self {
        Self {
            max_iterations: 40,
            confirmation_timeout_ms: 60_000,
            show_reasoning: false,
            show_token_usage: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuntimeConfig {
    pub max_concurrent_model_calls: usize,
    pub tool_parallelism: usize,
    pub tool_hard_ceiling_sec: u64,
    pub max_context_bytes: usize,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_concurrent_model_calls: 3,
            tool_parallelism: 3,
            tool_hard_ceiling_sec: 3600,
            max_context_bytes: 200_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkspaceConfig {
    /// Extra allowed roots outside the default agent workspace.
    pub allowed_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PermissionsConfig {
    /// `bypassPermissions` | `default` | `readOnly` | `plan`
    pub mode: String,
    pub safe_commands: Vec<String>,
}

impl Default for PermissionsConfig {
    fn default() -> Self {
        Self {
            mode: "bypassPermissions".into(),
            safe_commands: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PrivacyConfig {
    /// Deny every non-loopback/non-private provider host.
    pub local_only: bool,
    pub allowed_hosts: Vec<String>,
    pub max_context_bytes: Option<usize>,
    pub include_comments: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SkillsConfig {
    pub disabled: Vec<String>,
    pub source_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateConfig {
    pub poll_interval_secs: u64,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            poll_interval_secs: 0,
        }
    }
}

impl GatewayConfig {
    pub fn load_or_default(gateway_yaml: &Path) -> (Self, Option<String>) {
        if !gateway_yaml.exists() {
            return (Self::default(), None);
        }
        match std::fs::read_to_string(gateway_yaml) {
            Ok(text) => match serde_yaml::from_str::<GatewayConfig>(&text) {
                Ok(cfg) => (cfg.normalized(), None),
                Err(e) => (
                    Self::default(),
                    Some(format!("gateway.yaml parse failed, using defaults: {e}")),
                ),
            },
            Err(e) => (
                Self::default(),
                Some(format!("gateway.yaml unreadable: {e}")),
            ),
        }
    }

    /// Apply the documented fallbacks for illegal values.
    pub fn normalized(mut self) -> Self {
        if self.http.bind.trim().is_empty() {
            self.http.bind = "127.0.0.1".into();
        }
        if self.http.body_limit_bytes == 0 {
            self.http.body_limit_bytes = 8 * 1024 * 1024;
        }
        if self.agent_loop.max_iterations == 0 {
            self.agent_loop.max_iterations = 40;
        }
        if self.runtime.max_context_bytes == 0 {
            self.runtime.max_context_bytes = 200_000;
        }
        if let Some(v) = self.privacy.max_context_bytes {
            if v > 0 {
                self.runtime.max_context_bytes = v;
            }
        }
        if !matches!(
            self.permissions.mode.as_str(),
            "bypassPermissions" | "default" | "readOnly" | "plan"
        ) {
            self.permissions.mode = "bypassPermissions".into();
        }
        if self.pool.max_processes == 0 {
            self.pool.max_processes = 5;
        }
        if self.http.web_root.as_deref().map(|s| s.trim().is_empty()).unwrap_or(false) {
            self.http.web_root = None;
        }
        self
    }

    pub fn allowed_roots(&self) -> Vec<PathBuf> {
        self.workspace
            .allowed_paths
            .iter()
            .filter(|p| Path::new(p).is_absolute())
            .map(PathBuf::from)
            .collect()
    }

    pub fn is_loopback_bind(&self) -> bool {
        matches!(self.http.bind.as_str(), "127.0.0.1" | "::1" | "localhost")
    }

    pub fn privacy_policy(&self) -> crate::privacy_policy::Policy {
        crate::privacy_policy::Policy {
            local_only: self.privacy.local_only,
            allowed_hosts: self.privacy.allowed_hosts.clone(),
            max_context_bytes: self.runtime.max_context_bytes,
            include_comments: self.privacy.include_comments,
        }
    }
}

/// UI-mutable settings persisted separately from gateway.yaml.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub thinking: bool,
    pub local_only: bool,
    pub language: String,
    pub max_context_bytes: usize,
    pub show_reasoning: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider_id: None,
            model: None,
            thinking: false,
            local_only: false,
            language: "zh-CN".into(),
            max_context_bytes: 200_000,
            show_reasoning: false,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_style_yaml_parses() {
        let yaml = r#"
http:
  bind: "127.0.0.1"
  bodyLimitBytes: 8388608
  webRoot: "/opt/officeai-wps"
logging:
  level: debug
  retentionDays: 7
agentLoop:
  maxIterations: 25
privacy:
  localOnly: true
  allowedHosts: ["models.lan"]
permissions:
  mode: default
"#;
        let cfg: GatewayConfig = serde_yaml::from_str(yaml).unwrap();
        let cfg = cfg.normalized();
        assert_eq!(cfg.http.bind, "127.0.0.1");
        assert_eq!(cfg.http.web_root.as_deref(), Some("/opt/officeai-wps"));
        assert_eq!(cfg.logging.level, "debug");
        assert_eq!(cfg.agent_loop.max_iterations, 25);
        assert!(cfg.privacy.local_only);
        assert_eq!(cfg.privacy_policy().allowed_hosts, vec!["models.lan"]);
    }

    #[test]
    fn illegal_values_fall_back() {
        let yaml = "permissions:\n  mode: nope\nhttp:\n  bodyLimitBytes: 0\n";
        let cfg = serde_yaml::from_str::<GatewayConfig>(yaml).unwrap().normalized();
        assert_eq!(cfg.permissions.mode, "bypassPermissions");
        assert_eq!(cfg.http.body_limit_bytes, 8 * 1024 * 1024);
    }
}