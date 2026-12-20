//! An MCP client (task 0370): connects to a Model Context Protocol server over stdio or streamable
//! HTTP, lists its tools on connect and whenever it says the list changed, and calls them with a
//! per-call timeout. [`spawn_source`] keeps one server connected, reconnects with a bounded
//! backoff, and offers its tools to the agent harness as a [`fm_agent::ToolSource`].
//!
//! The client offers its newest protocol version ([`PROTOCOL_VERSION`]) and accepts any of
//! [`SUPPORTED_VERSIONS`] the server answers with; another one is refused with both named. This crate knows nothing of settings or secrets: the host resolves them and passes a
//! ready transport.

mod client;
mod content;
mod error;
mod http;
mod jsonrpc;
mod source;
mod sse;
mod stdio;
mod transport;
mod version;

pub use client::{ClientOptions, McpClient, ToolCallOutcome, ToolDef};
pub use error::McpError;
pub use http::{HttpConfig, HttpTransport};
pub use source::{McpHandle, Policy, SourceStatus, TransportFactory, spawn_source};
pub use stdio::{StdioConfig, StdioTransport};
pub use transport::Transport;
pub use version::negotiate;

/// The newest MCP protocol version this client implements; the one it offers.
pub const PROTOCOL_VERSION: &str = SUPPORTED_VERSIONS[0];

/// The protocol versions this client speaks, newest first (task 0470). It uses only
/// `initialize`, `tools/list` and `tools/call`, which these versions share; a server answers an
/// offer it does not know with the version it prefers.
pub const SUPPORTED_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
