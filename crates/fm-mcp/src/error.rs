use thiserror::Error;

/// Why an MCP operation failed.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpError {
    /// The server could not be started or reached.
    #[error("cannot reach the server: {0}")]
    Connect(String),
    /// The connection ended.
    #[error("the connection to the server ended")]
    Closed,
    /// The server did not answer in time.
    #[error("the server did not answer in time")]
    Timeout,
    /// The server sent something that is not valid MCP.
    #[error("the server sent an invalid message: {0}")]
    Protocol(String),
    /// The server answers with a protocol version this client does not implement.
    #[error("the server speaks protocol version {0}, Procyon supports {1}")]
    Version(String, String),
    /// The server returned a JSON-RPC error.
    #[error("the server reported an error ({code}): {message}")]
    Rpc {
        /// The JSON-RPC error code.
        code: i64,
        /// The server's message.
        message: String,
        /// The error's `data`, when it has any.
        data: Option<serde_json::Value>,
    },
    /// The tool ran and reported failure (`isError`).
    #[error("{0}")]
    Tool(String),
}
