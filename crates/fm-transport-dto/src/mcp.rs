//! Transport types for the MCP tool servers of the agent (task 0370).

use std::fmt;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// Where a configured server stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum McpServerStateDto {
    /// Switched off in the settings.
    Disabled,
    /// Connecting for the first time.
    Connecting,
    /// Connected and offering tools.
    Connected,
    /// The connection dropped and is being re-established.
    Reconnecting,
    /// Given up after repeated failures; turn it off and on to try again.
    Unavailable,
    /// Stopped.
    Stopped,
}

/// The state of one configured MCP server, for the settings page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStatusDto {
    /// The server's name in the settings.
    pub name: String,
    /// Where it stands.
    pub state: McpServerStateDto,
    /// How many tools it offers while connected.
    pub tools: u32,
    /// The last failure or the attempt under way, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A secret value to keep in the credential store (an environment value or an HTTP credential of an
/// MCP server). The value is never returned and never printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoreMcpSecretRequestDto {
    /// What the credential store's own UI shows for it, for example `MCP files: API_KEY`.
    pub label: String,
    /// The secret itself.
    pub value: String,
}

impl fmt::Debug for StoreMcpSecretRequestDto {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoreMcpSecretRequestDto")
            .field("label", &self.label)
            .field("value", &"<redacted>")
            .finish()
    }
}

/// The reference to a stored secret, to put in the server's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct McpSecretDto {
    /// The credential reference.
    pub secret: Uuid,
}
