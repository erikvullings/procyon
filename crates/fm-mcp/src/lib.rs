//! An MCP client (task 0370): connects to a Model Context Protocol server over stdio or streamable
//! HTTP, lists its tools on connect and whenever it says the list changed, and calls them with a
//! per-call timeout. [`spawn_source`] keeps one server connected, reconnects with a bounded
//! backoff, and offers its tools to the agent harness as a [`fm_agent::ToolSource`].
//!
//! The protocol version is pinned ([`PROTOCOL_VERSION`]); a server that answers with another one is
//! refused. This crate knows nothing of settings or secrets: the host resolves them and passes a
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

pub use client::{ClientOptions, McpClient, ToolCallOutcome, ToolDef};
pub use error::McpError;
pub use http::{HttpConfig, HttpTransport};
pub use source::{McpHandle, Policy, SourceStatus, TransportFactory, spawn_source};
pub use stdio::{StdioConfig, StdioTransport};
pub use transport::Transport;

/// The MCP protocol version this client implements.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
