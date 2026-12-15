//! Application core: configuration, persistence, providers, tools, skills and
//! the agent turn loop. This crate is host-agnostic and platform-agnostic; the
//! local API and the office add-ins only talk to it through the types exported
//! here.

pub mod agent;
pub mod audit;
pub mod client_broker;
pub mod config;
pub mod diagnostics_config;
pub mod docs;
pub mod events;
pub mod paths;
pub mod providers;
pub mod session;
pub mod skills;
pub mod state;
pub mod tools;

pub use agent::{AgentRunner, HostContext, TurnParams, TurnResult};
pub use config::{GatewayConfig, Settings};
pub use events::AgentEvent;
pub use paths::Paths;
pub use privacy_policy as privacy_policy;
pub use state::Core;

/// Product version, shared by the agent binary and the add-in bootstrap.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Wire protocol version. Bump when the JSON-RPC surface changes.
pub const PROTOCOL_VERSION: u32 = 1;