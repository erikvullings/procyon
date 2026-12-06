//! The `FileManagerService` capabilities for mcp servers.

use super::*;

impl FileManagerService {
    /// Starts the MCP servers the settings enable, the first time a request could use their tools
    /// (task 0370).
    pub(super) async fn ensure_mcp_started(&self) {
        self.plugin_manager.sync_agent_tools(self.mcp.sources());
        self.mcp.set_desired(&self.mcp_servers());
        self.mcp.ensure_started().await;
    }

    pub(super) fn mcp_servers(&self) -> Vec<fm_settings::McpServerSettings> {
        self.settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .mcp_servers
            .clone()
    }

    /// Where each configured MCP server stands (task 0370).
    pub fn mcp_server_status(&self) -> Vec<fm_transport_dto::McpServerStatusDto> {
        self.mcp.statuses(&self.mcp_servers())
    }

    /// Keeps a secret value of an MCP server in the credential store and returns the reference to
    /// put in its settings (task 0370). The value is never returned or logged.
    ///
    /// # Errors
    ///
    /// [`ApplicationError`] when the value is empty or too long, or the store refuses it.
    pub async fn store_mcp_secret(
        &self,
        request: fm_transport_dto::StoreMcpSecretRequestDto,
    ) -> Result<fm_transport_dto::McpSecretDto, ApplicationError> {
        const MAX_SECRET_CHARS: usize = 16 * 1024;
        if request.value.is_empty() || request.value.chars().count() > MAX_SECRET_CHARS {
            return Err(ApplicationError::InvalidRequest(
                "the secret is empty or too long".to_owned(),
            ));
        }
        let label: String = request.label.chars().take(120).collect();
        self.mcp
            .store_secret(&label, &request.value)
            .await
            .map(|secret| fm_transport_dto::McpSecretDto { secret })
            .map_err(|_| ApplicationError::Internal)
    }

    /// Deletes a secret stored for an MCP server that was never saved, so abandoning the settings
    /// leaves nothing behind (task 0370). A secret a saved server uses, or any other credential, is
    /// left alone. Returns whether it was deleted.
    pub async fn discard_mcp_secret(&self, secret: uuid::Uuid) -> bool {
        let referenced = || -> std::collections::HashSet<uuid::Uuid> {
            self.mcp_servers()
                .iter()
                .flat_map(fm_settings::McpServerSettings::secrets)
                .collect()
        };
        self.mcp.discard_secret(secret, referenced).await
    }

    /// Stops the MCP servers; a stdio server does not outlive the app (task 0370).
    pub async fn shutdown_mcp(&self) {
        self.mcp.shutdown().await;
    }
}
