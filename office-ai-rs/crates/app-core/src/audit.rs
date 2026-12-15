//! Minimal, privacy-preserving audit trail.
//!
//! Records *what happened* (tool name, plan id, operation counts, outcome) but
//! never document content, cell values or API keys.

use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum AuditEvent {
    PlanProposed {
        session_id: String,
        plan_id: String,
        operations: usize,
        summary: String,
    },
    PlanApplied {
        session_id: String,
        plan_id: String,
        applied: bool,
        applied_operations: usize,
    },
    ToolInvoked {
        session_id: String,
        turn_id: String,
        tool: String,
        ok: bool,
    },
}

pub struct AuditLog {
    dir: PathBuf,
    lock: Mutex<()>,
}

impl AuditLog {
    pub fn new(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            lock: Mutex::new(()),
        }
    }

    fn append(&self, event: &AuditEvent) {
        let _guard = self.lock.lock();
        let date = Utc::now().format("%Y-%m-%d").to_string();
        let path = self.dir.join(format!("audit-{date}.jsonl"));
        let line = serde_json::to_string(&serde_json::json!({
            "ts": Utc::now().to_rfc3339(),
            "event": event,
        }));
        if let Ok(line) = line {
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    pub fn record_plan(&self, session_id: &str, plan: &action_plan::ActionPlan) {
        self.append(&AuditEvent::PlanProposed {
            session_id: session_id.to_string(),
            plan_id: plan.plan_id.clone().unwrap_or_default(),
            operations: plan.operations.len(),
            summary: plan.summary.clone(),
        });
    }

    pub fn record_action(&self, session_id: &str, result: &action_plan::ActionResult) {
        self.append(&AuditEvent::PlanApplied {
            session_id: session_id.to_string(),
            plan_id: result.plan_id.clone(),
            applied: result.applied,
            applied_operations: result.applied_operations,
        });
    }

    pub fn record_tool(&self, session_id: &str, turn_id: &str, tool: &str, ok: bool) {
        self.append(&AuditEvent::ToolInvoked {
            session_id: session_id.to_string(),
            turn_id: turn_id.to_string(),
            tool: tool.to_string(),
            ok,
        });
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}