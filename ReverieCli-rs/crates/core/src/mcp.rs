//! Native MCP connections shared by manual and plugin configuration.
pub mod client_requests;
pub mod config;
pub(crate) mod model_projection;
pub(crate) mod privacy;
pub(crate) mod result;
mod runtime;
mod sse;
mod transport;

pub use config::{McpConfigStore, ServerConfig, Transport, effective_servers};
pub use runtime::{
    AuthorizationHeaders, DiscoveryOptions, McpCallLease, McpRuntime, McpSnapshot, McpTool,
};
pub use transport::{Delivery, Failure, Notify};

#[cfg(test)]
mod tests;
