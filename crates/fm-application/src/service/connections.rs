//! The `FileManagerService` capabilities for connections.

use super::*;

impl FileManagerService {
    /// Lists every stored connection profile with its current runtime status
    /// (spec §16 `GET /api/v1/connections`, task 0103).
    pub async fn list_connections(&self) -> Result<Vec<ConnectionDto>, ApplicationError> {
        self.connections.list_connections().await
    }

    /// Loads a single connection profile with its current runtime status
    /// (spec §16 `GET /api/v1/connections/{connectionId}`, task 0103).
    pub async fn get_connection(&self, id: Uuid) -> Result<ConnectionDto, ApplicationError> {
        self.connections.get_connection(id).await
    }

    /// Creates and persists a new connection profile (spec §16
    /// `POST /api/v1/connections`, task 0103).
    pub async fn create_connection(
        &self,
        request: CreateConnectionRequestDto,
    ) -> Result<ConnectionDto, ApplicationError> {
        self.connections.create_connection(request).await
    }

    /// Updates an existing connection profile, optionally replacing its
    /// stored credential (spec §16 `PUT /api/v1/connections/{connectionId}`,
    /// task 0103).
    pub async fn update_connection(
        &self,
        id: Uuid,
        request: UpdateConnectionRequestDto,
    ) -> Result<ConnectionDto, ApplicationError> {
        self.connections.update_connection(id, request).await
    }

    /// Deletes a connection profile and its stored credential, if any (spec
    /// §16 `DELETE /api/v1/connections/{connectionId}`, task 0103).
    pub async fn delete_connection(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.connections.delete_connection(id).await
    }

    /// Attempts to connect (spec §16
    /// `POST /api/v1/connections/{connectionId}/connect`, task 0103).
    pub async fn connect_connection(&self, id: Uuid) -> Result<ConnectionDto, ApplicationError> {
        self.connections.connect_connection(id).await
    }

    /// What importing the backend machine's `~/.ssh/config` would do (task 0505): every concrete
    /// host with whether a saved connection of that name would be updated.
    pub async fn preview_ssh_config_import(
        &self,
    ) -> Result<fm_transport_dto::SshConfigPreviewDto, ApplicationError> {
        let path = crate::remote::ssh_config_import::default_config_path()
            .unwrap_or_else(|| std::path::PathBuf::from(".ssh/config"));
        self.connections.preview_ssh_config_import(path).await
    }

    /// [`Self::preview_ssh_config_import`] for the config file at `path`.
    pub async fn preview_ssh_config_import_from(
        &self,
        path: std::path::PathBuf,
    ) -> Result<fm_transport_dto::SshConfigPreviewDto, ApplicationError> {
        self.connections.preview_ssh_config_import(path).await
    }

    /// Creates or updates a saved connection for each alias of `~/.ssh/config` (task 0505).
    pub async fn import_ssh_config(
        &self,
        aliases: Vec<String>,
    ) -> Result<fm_transport_dto::SshConfigImportResultDto, ApplicationError> {
        let path = crate::remote::ssh_config_import::default_config_path()
            .unwrap_or_else(|| std::path::PathBuf::from(".ssh/config"));
        self.connections.import_ssh_config(path, aliases).await
    }

    /// [`Self::import_ssh_config`] for the config file at `path`.
    pub async fn import_ssh_config_from(
        &self,
        path: std::path::PathBuf,
        aliases: Vec<String>,
    ) -> Result<fm_transport_dto::SshConfigImportResultDto, ApplicationError> {
        self.connections.import_ssh_config(path, aliases).await
    }

    /// Delivers the person's answers to a round of SSH login questions, or cancels it with
    /// `None` (keyboard-interactive, task 0505). `NotFound` when no such round is waiting (it
    /// timed out or was answered) or the number of answers does not match the questions.
    pub fn answer_ssh_prompt(
        &self,
        prompt_id: Uuid,
        answers: Option<Vec<String>>,
    ) -> Result<(), ApplicationError> {
        if self.ssh_prompts.answer(prompt_id, answers) {
            Ok(())
        } else {
            Err(ApplicationError::NotFound)
        }
    }

    /// Marks a connection as disconnected (spec §16
    /// `POST /api/v1/connections/{connectionId}/disconnect`, task 0103).
    pub async fn disconnect_connection(&self, id: Uuid) -> Result<ConnectionDto, ApplicationError> {
        self.connections.disconnect_connection(id).await
    }

    /// Checks whether a connection's configuration and credential are
    /// currently usable, without changing its tracked status (spec §16
    /// `POST /api/v1/connections/{connectionId}/test`, task 0103).
    pub async fn test_connection(&self, id: Uuid) -> Result<ConnectionDto, ApplicationError> {
        self.connections.test_connection(id).await
    }

    /// Probes an SSH connection's currently presented host key without
    /// authenticating (task 0104, spec §6.4's mandatory explicit
    /// confirmation flow).
    pub async fn probe_ssh_host_key(
        &self,
        id: Uuid,
    ) -> Result<fm_transport_dto::HostKeyProbeDto, ApplicationError> {
        self.connections.probe_ssh_host_key(id).await
    }

    /// Accepts (persists) a host-key fingerprint for an SSH connection (task
    /// 0104, spec §6.4) - the only path that ever writes to the known-hosts
    /// store, and only after re-probing to confirm the host is still
    /// presenting exactly the fingerprint being accepted (defense against
    /// confirming a stale or attacker-supplied value passed by a caller).
    ///
    /// A connection configured with
    /// [`fm_connections::HostKeyPolicy::RequireKnownHost`] refuses to
    /// establish first-time trust through this call (it only ever succeeds
    /// once a fingerprint is already known by some other means); it may
    /// still be used to re-confirm a changed key that was previously known.
    pub async fn accept_ssh_host_key(
        &self,
        id: Uuid,
        fingerprint: String,
    ) -> Result<(), ApplicationError> {
        self.connections.accept_ssh_host_key(id, fingerprint).await
    }

    /// Begins a OneDrive OAuth authorization attempt for a saved connection
    /// (task 0110, spec §19): binds the loopback callback listener and
    /// returns an attempt id plus the Microsoft authorization URL for the
    /// caller (the frontend adapter) to open in the system browser, while
    /// the callback wait, token exchange and credential persistence run in
    /// the background. See `onedrive::OneDriveAuthorizationService` for the
    /// full state machine.
    pub async fn begin_onedrive_authorization(
        &self,
        connection_id: Uuid,
    ) -> Result<fm_transport_dto::BeginOneDriveAuthorizationResponseDto, ApplicationError> {
        self.onedrive.begin_authorization(connection_id).await
    }

    /// The drives the OneDrive connection's account can root the connection at: its own drive,
    /// folders shared with it and the libraries of the sites it follows (task 0507).
    pub async fn onedrive_drive_options(
        &self,
        connection_id: Uuid,
    ) -> Result<fm_transport_dto::OneDriveDriveOptionsDto, ApplicationError> {
        self.onedrive.drive_options(connection_id).await
    }

    /// Polls a OneDrive authorization attempt's current status (task 0110).
    pub async fn onedrive_authorization_attempt(
        &self,
        attempt_id: Uuid,
    ) -> Result<fm_transport_dto::OneDriveAuthorizationAttemptDto, ApplicationError> {
        self.onedrive.attempt_status(attempt_id).await
    }

    /// Cancels a pending OneDrive authorization attempt (task 0110).
    /// Idempotent for an attempt that has already reached a terminal state.
    pub async fn cancel_onedrive_authorization(
        &self,
        attempt_id: Uuid,
    ) -> Result<fm_transport_dto::OneDriveAuthorizationAttemptDto, ApplicationError> {
        self.onedrive.cancel_authorization(attempt_id).await
    }

    /// Opens an interactive remote shell channel on an SSH connection for
    /// the embedded terminal drawer (task 0105, extending task 0126),
    /// starting in `remote_path` if given.
    ///
    /// Reuses the same pooled SSH session an open SFTP browse for
    /// `connection_id` already established rather than dialing again, and
    /// reports [`ApplicationError::InvalidRequest`] (not a silent local
    /// fallback) if `connection_id` does not name an SSH connection.
    pub async fn open_remote_shell(
        &self,
        connection_id: Uuid,
        remote_path: Option<&str>,
        term: &str,
        cols: u16,
        rows: u16,
    ) -> Result<fm_ssh::RemoteShellChannel, ApplicationError> {
        self.remote_terminals
            .open_shell(connection_id, remote_path, term, cols, rows)
            .await
    }
}
