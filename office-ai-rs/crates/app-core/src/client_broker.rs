//! Round-trip broker for tools and confirmations that must run in the office
//! host (plugin side): `host_jsa_exec`, action-plan apply results, and
//! permission prompts.
//!
//! The agent emits a request event, the plugin performs the work, then the
//! plugin posts `session/tool_result` (or `permission/response`) back through
//! the local API. The broker matches the response to the waiting turn.

use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Debug, Clone)]
pub struct ClientToolResult {
    pub ok: bool,
    pub output: String,
}

#[derive(Default, Clone)]
pub struct ClientToolBroker {
    tools: std::sync::Arc<Mutex<HashMap<String, oneshot::Sender<ClientToolResult>>>>,
    permissions: std::sync::Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    actions: std::sync::Arc<Mutex<HashMap<String, oneshot::Sender<serde_json::Value>>>>,
}

impl ClientToolBroker {
    pub fn new() -> Self {
        Self::default()
    }

    fn expect_tool(&self, id: &str) -> oneshot::Receiver<ClientToolResult> {
        let (tx, rx) = oneshot::channel();
        self.tools.lock().insert(id.to_string(), tx);
        rx
    }

    /// Complete a pending host tool call (called from the RPC handler).
    pub fn complete_tool(&self, id: &str, result: ClientToolResult) -> bool {
        match self.tools.lock().remove(id) {
            Some(tx) => tx.send(result).is_ok(),
            None => false,
        }
    }

    /// Wait for the host to finish `tool_call_id`.
    pub async fn await_tool(&self, tool_call_id: &str, timeout: Duration) -> Result<ClientToolResult> {
        let rx = self.expect_tool(tool_call_id);
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => Err(anyhow!("host tool channel closed")),
            Err(_) => {
                self.tools.lock().remove(tool_call_id);
                Err(anyhow!("host tool timed out after {}s", timeout.as_secs()))
            }
        }
    }

    pub fn expect_permission(&self, correlation_id: &str) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        self.permissions.lock().insert(correlation_id.to_string(), tx);
        rx
    }

    pub fn complete_permission(&self, correlation_id: &str, allow: bool) -> bool {
        match self.permissions.lock().remove(correlation_id) {
            Some(tx) => tx.send(allow).is_ok(),
            None => false,
        }
    }

    pub fn expect_action(&self, plan_id: &str) -> oneshot::Receiver<serde_json::Value> {
        let (tx, rx) = oneshot::channel();
        self.actions.lock().insert(plan_id.to_string(), tx);
        rx
    }

    pub fn complete_action(&self, plan_id: &str, result: serde_json::Value) -> bool {
        match self.actions.lock().remove(plan_id) {
            Some(tx) => tx.send(result).is_ok(),
            None => false,
        }
    }

    pub fn pending_counts(&self) -> (usize, usize, usize) {
        (
            self.tools.lock().len(),
            self.permissions.lock().len(),
            self.actions.lock().len(),
        )
    }

    /// Drop every pending request belonging to a cancelled turn/session.
    pub fn clear(&self, ids: &[String]) {
        let mut tools = self.tools.lock();
        let mut perms = self.permissions.lock();
        for id in ids {
            tools.remove(id);
            perms.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tool_roundtrip() {
        let b2 = std::sync::Arc::new(ClientToolBroker::new());
        let b3 = b2.clone();
        let waiter = tokio::spawn(async move {
            b3.await_tool("call-1", Duration::from_secs(2)).await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        b2.complete_tool(
            "call-1",
            ClientToolResult {
                ok: true,
                output: "done".into(),
            },
        );
        let result = waiter.await.unwrap().unwrap();
        assert!(result.ok);
        assert_eq!(result.output, "done");
    }
}