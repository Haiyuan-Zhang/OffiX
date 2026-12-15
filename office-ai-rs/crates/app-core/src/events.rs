//! Events emitted while a turn runs. The local API maps these to
//! `session/update` JSON-RPC notifications.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TurnStarted {
        turn_id: String,
    },
    TextDelta {
        text: String,
    },
    ThoughtDelta {
        text: String,
    },
    ToolCall {
        tool_call_id: String,
        tool_name: String,
        input: serde_json::Value,
    },
    ToolResult {
        tool_call_id: String,
        tool_name: String,
        status: String,
        output: String,
        duration_ms: u64,
    },
    /// Host-executed tool (plugin must run it and post `session/tool_result`).
    ClientToolRequest {
        tool_call_id: String,
        tool_name: String,
        input: serde_json::Value,
        timeout_secs: u64,
    },
    PermissionRequest {
        correlation_id: String,
        kind: String,
        message: String,
        timeout_secs: u64,
    },
    ActionPlan {
        plan_id: String,
        plan: action_plan::ActionPlan,
        preview: action_plan::ActionPreview,
    },
    Todos {
        items: Vec<serde_json::Value>,
    },
    TurnFinished {
        turn_id: String,
        stop_reason: String,
        assistant_text: String,
        iterations: u32,
    },
    Error {
        code: String,
        message: String,
    },
}