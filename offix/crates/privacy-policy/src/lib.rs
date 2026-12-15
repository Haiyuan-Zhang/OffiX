//! Outbound data policy.
//!
//! `local-only` mode is enforced here (server side), not just hidden in the UI:
//! any provider whose host is not loopback / a user-allowlisted private host is
//! rejected before a request is made.

use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    /// `local-only` forbids public hosts entirely.
    pub local_only: bool,
    /// Extra hosts explicitly allowed in local-only mode (LAN model servers).
    pub allowed_hosts: Vec<String>,
    /// Never send more than this many bytes of document context per request.
    pub max_context_bytes: usize,
    /// Include document comments in context (off by default).
    pub include_comments: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            local_only: false,
            allowed_hosts: Vec::new(),
            max_context_bytes: 200_000,
            include_comments: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EgressDecision {
    Allow,
    Deny(String),
}

impl Policy {
    /// Decide whether a provider base URL may be contacted.
    pub fn check_egress(&self, base_url: &str) -> EgressDecision {
        let parsed = match Url::parse(base_url) {
            Ok(u) => u,
            Err(e) => return EgressDecision::Deny(format!("invalid base_url: {e}")),
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return EgressDecision::Deny(format!("unsupported scheme {}", parsed.scheme()));
        }
        let Some(host) = parsed.host_str() else {
            return EgressDecision::Deny("base_url has no host".into());
        };
        if !self.local_only {
            return EgressDecision::Allow;
        }
        if is_loopback_or_private(host) || self.allowed_hosts.iter().any(|h| h == host) {
            EgressDecision::Allow
        } else {
            EgressDecision::Deny(format!(
                "local-only mode blocks outbound host {host}; add it to allowed_hosts to permit"
            ))
        }
    }

    /// Trim an outgoing context to the configured budget without splitting a
    /// UTF-8 code point. Returns `(text, truncated)`.
    pub fn clamp_context(&self, text: &str) -> (String, bool) {
        if text.len() <= self.max_context_bytes {
            return (text.to_string(), false);
        }
        let mut end = self.max_context_bytes;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        (text[..end].to_string(), true)
    }
}

pub fn is_loopback_or_private(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_private() || v4.is_link_local()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unique_local()
                    || v6.is_unicast_link_local()
                    || v6.to_ipv4_mapped().map(|v4| v4.is_loopback() || v4.is_private()).unwrap_or(false)
            }
        };
    }
    // `*.local` mDNS names are treated as LAN-local.
    host.ends_with(".local")
}

/// Remove obviously sensitive values before they reach a log line.
pub fn redact_secrets(input: &str) -> String {
    let mut out = input.to_string();
    let patterns = [
        r#"(?i)(api[_-]?key\s*[":=]\s*")[^"\s,}]{8,}"#,
        r#"(?i)(authorization\s*[":=]\s*bearer\s+)[^\s"]+"#,
        r"(?i)(sk-[a-zA-Z0-9]{8,})",
    ];
    for (idx, p) in patterns.iter().enumerate() {
        let re = regex::Regex::new(p).unwrap();
        out = re
            .replace_all(&out, |caps: &regex::Captures| {
                if idx == 0 || idx == 1 {
                    format!("{}<redacted>", &caps[1])
                } else {
                    "sk-<redacted>".to_string()
                }
            })
            .to_string();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_only_blocks_public_hosts() {
        let policy = Policy {
            local_only: true,
            ..Policy::default()
        };
        assert_eq!(
            policy.check_egress("https://api.openai.com/v1"),
            EgressDecision::Deny(
                "local-only mode blocks outbound host api.openai.com; add it to allowed_hosts to permit".into()
            )
        );
        assert_eq!(
            policy.check_egress("http://127.0.0.1:11434"),
            EgressDecision::Allow
        );
        assert_eq!(
            policy.check_egress("http://192.168.1.9:8000/v1"),
            EgressDecision::Allow
        );
    }

    #[test]
    fn allowlist_extends_local_only() {
        let policy = Policy {
            local_only: true,
            allowed_hosts: vec!["models.corp.internal".into()],
            ..Policy::default()
        };
        assert_eq!(
            policy.check_egress("https://models.corp.internal/v1"),
            EgressDecision::Allow
        );
    }

    #[test]
    fn clamp_keeps_utf8_boundaries() {
        let policy = Policy {
            max_context_bytes: 5,
            ..Policy::default()
        };
        let (text, truncated) = policy.clamp_context("中文内容");
        assert!(truncated);
        assert!(text.is_char_boundary(text.len()));
    }

    #[test]
    fn redacts_keys() {
        let line = r#"request api_key: "sk-abcdefghijklmnop", Authorization: Bearer abcdef"#;
        let redacted = redact_secrets(line);
        assert!(!redacted.contains("sk-abcdefghijklmnop"));
        assert!(redacted.contains("<redacted>"));
    }
}