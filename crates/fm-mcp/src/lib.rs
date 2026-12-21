//! An MCP client (task 0370): connects to a Model Context Protocol server over stdio or streamable
//! HTTP, lists its tools on connect and whenever it says the list changed, and calls them with a
//! per-call timeout. [`spawn_source`] keeps one server connected, reconnects with a bounded
//! backoff, and offers its tools to the agent harness as a [`sendril_agent::ToolSource`].
//!
//! The client speaks the stateless revision 2026-07-28 ([`PROTOCOL_VERSION`]: no handshake, the
//! version and capabilities in each request's `_meta`) and the handshake-based revisions of
//! [`LEGACY_VERSIONS`]. It probes a new connection with `server/discover` and falls back to
//! `initialize` when the server does not answer it as a modern server; a version no list covers is
//! refused with both sides named. This crate knows nothing of settings or secrets: the host resolves them and passes a
//! ready transport.

mod client;
mod content;
mod error;
mod headers;
mod http;
mod input;
mod jsonrpc;
mod listen;
mod source;
mod sse;
mod stdio;
mod tasks;
mod transport;
mod version;

pub use client::{CacheScope, ClientOptions, Era, McpClient, Setup, ToolCallOutcome, ToolDef};
pub use error::McpError;
pub use http::{HttpConfig, HttpTransport};
pub use input::{InputCapabilities, InputHandler};
pub use source::{
    McpHandle, Policy, SourceStatus, TransportFactory, spawn_source, spawn_source_with_input,
};
pub use stdio::{StdioConfig, StdioTransport};
pub use transport::{ServerNotification, Transport};
pub use version::negotiate;
/// The newest MCP protocol version this client implements, and the one it tries first: stateless,
/// with the version and capabilities in every request's `_meta`.
pub const PROTOCOL_VERSION: &str = "2026-07-28";

/// The versions with an `initialize` handshake, newest first (task 0470). The client uses only
/// `initialize`, `tools/list` and `tools/call`, which they share; a server answers an offer it
/// does not know with the version it prefers.
pub const LEGACY_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Every version this client speaks, newest first.
pub const SUPPORTED_VERSIONS: &[&str] = &[
    "2026-07-28",
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];
