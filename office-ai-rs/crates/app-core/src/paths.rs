//! Filesystem layout for the local agent.
//!
//! Mirrors the reference distribution layout while dropping the cloud/auth
//! directories that only existed for login:
//!
//! ```text
//! ~/.officeai/local/
//! ├── gateway/
//! │   ├── gateway.yaml            # http / logging / pool settings
//! │   ├── officeai-http-port.dat  # candidate ports, comma separated
//! │   └── gateway.port            # active port
//! └── agent/
//!     ├── config.yaml              # agent behaviour
//!     ├── providers.json           # provider registry (no secrets)
//!     ├── credentials/             # keychain index / encrypted fallback
//!     ├── sessions/                # one JSON file per conversation
//!     ├── skills/                  # SKILL.md packages
//!     ├── tools/                   # optional user tool packages
//!     ├── workspace/               # default file fence
//!     ├── artifacts/               # generated files handed to the host
//!     ├── logs/                    # rolling JSON logs
//!     └── audit/                   # action-plan audit trail
//! ```

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// `personal` / `enterprise` edition directory.
pub const EDITION: &str = "local";

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
    pub gateway_dir: PathBuf,
    pub agent_dir: PathBuf,
}

impl Paths {
    /// Resolve from `OFFICEAI_AGENT_ROOT` or the platform data directory.
    pub fn resolve() -> Result<Self> {
        if let Some(root) = std::env::var_os("OFFICEAI_AGENT_ROOT") {
            let agent_dir = PathBuf::from(root);
            let root = agent_dir
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| agent_dir.clone());
            return Ok(Self::from_agent_dir(root, agent_dir));
        }
        let home = dirs::home_dir().context("cannot resolve home directory")?;
        let root = home.join(".officeai").join(EDITION);
        let agent_dir = root.join("agent");
        Ok(Self::from_agent_dir(root, agent_dir))
    }

    pub fn from_agent_dir(root: PathBuf, agent_dir: PathBuf) -> Self {
        let gateway_dir = root.join("gateway");
        Self {
            root,
            gateway_dir,
            agent_dir,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        for dir in [
            &self.root,
            &self.gateway_dir,
            &self.agent_dir,
            &self.sessions_dir(),
            &self.skills_dir(),
            &self.tools_dir(),
            &self.workspace_dir(),
            &self.artifacts_dir(),
            &self.logs_dir(),
            &self.audit_dir(),
            &self.credentials_dir(),
            &self.tmp_dir(),
        ] {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        Ok(())
    }

    pub fn gateway_yaml(&self) -> PathBuf {
        self.gateway_dir.join("gateway.yaml")
    }
    pub fn agent_yaml(&self) -> PathBuf {
        self.agent_dir.join("config.yaml")
    }
    pub fn port_dat(&self) -> PathBuf {
        self.gateway_dir.join("officeai-http-port.dat")
    }
    pub fn active_port(&self) -> PathBuf {
        self.gateway_dir.join("gateway.port")
    }
    pub fn providers_json(&self) -> PathBuf {
        self.agent_dir.join("providers.json")
    }
    pub fn sessions_dir(&self) -> PathBuf {
        self.agent_dir.join("sessions")
    }
    pub fn skills_dir(&self) -> PathBuf {
        self.agent_dir.join("skills")
    }
    pub fn tools_dir(&self) -> PathBuf {
        self.agent_dir.join("tools")
    }
    pub fn workspace_dir(&self) -> PathBuf {
        self.agent_dir.join("workspace")
    }
    pub fn artifacts_dir(&self) -> PathBuf {
        self.agent_dir.join("artifacts")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.agent_dir.join("logs")
    }
    pub fn audit_dir(&self) -> PathBuf {
        self.agent_dir.join("audit")
    }
    pub fn credentials_dir(&self) -> PathBuf {
        self.agent_dir.join("credentials")
    }
    pub fn tmp_dir(&self) -> PathBuf {
        self.agent_dir.join("tmp")
    }
    pub fn settings_json(&self) -> PathBuf {
        self.agent_dir.join("settings.json")
    }

    /// The default file fence: agent workspace plus any configured extra roots.
    pub fn fences(&self, extra: &[PathBuf]) -> Vec<PathBuf> {
        let mut out = vec![self.workspace_dir()];
        out.extend(extra.iter().cloned());
        out
    }

    pub fn redacted(&self) -> String {
        self.agent_dir.display().to_string()
    }

    pub fn is_under(&self, path: &Path, fences: &[PathBuf]) -> bool {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        fences.iter().any(|fence| {
            let fence = fence.canonicalize().unwrap_or_else(|_| fence.clone());
            canon.starts_with(&fence)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_derived_from_agent_dir() {
        let paths = Paths::from_agent_dir("/tmp/x".into(), "/tmp/x/agent".into());
        assert_eq!(paths.gateway_dir, PathBuf::from("/tmp/x/gateway"));
        assert_eq!(paths.sessions_dir(), PathBuf::from("/tmp/x/agent/sessions"));
    }

    #[test]
    fn fence_check() {
        let paths = Paths::from_agent_dir("/tmp/x".into(), "/tmp/x/agent".into());
        let fences = vec![PathBuf::from("/tmp/x/agent/workspace")];
        assert!(paths.is_under(Path::new("/tmp/x/agent/workspace/a/b.txt"), &fences));
        assert!(!paths.is_under(Path::new("/tmp/x/agent/other/b.txt"), &fences));
    }
}