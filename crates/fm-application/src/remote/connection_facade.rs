//! Connection facade (task 0122).
//!
//! Wraps [`ConnectionService`] and SSH host-key probing, returning fully
//! assembled [`ConnectionDto`] values rather than raw profile/status/error
//! tuples.

use crate::rejection::{Rejection, reason};
use std::sync::Arc;

use fm_connections::{
    ConnectionConfiguration, ConnectionDraft, ConnectionId, ConnectionProfile, ConnectionService,
    HostKeyPolicy, JsonFileConnectionRepository, SshConnectionConfiguration,
};
use fm_ssh::{HostKeyVerification, SshConnectTarget};
use fm_transport_dto::{
    ConnectionDto, CreateConnectionRequestDto, HostKeyHopDto, HostKeyProbeDto,
    UpdateConnectionRequestDto,
};
use uuid::Uuid;

use crate::error::ApplicationError;
use fm_connections::{
    ConnectionKind, ConnectionStatus, FtpConnectionConfiguration, OneDriveConnectionConfiguration,
    OneDriveDriveType, S3ConnectionConfiguration, SmbConnectionConfiguration,
    SshAuthenticationMethod, WebDavAuthenticationScheme, WebDavConnectionConfiguration,
};
use fm_credentials::SecretMaterial;
use fm_transport_dto::{
    ConnectionConfigurationDto, ConnectionKindDto, ConnectionSecretInputDto, ConnectionStatusDto,
    FtpConnectionConfigurationDto, HostKeyPolicyDto, OneDriveConnectionConfigurationDto,
    OneDriveDriveTypeDto, S3ConnectionConfigurationDto, SmbConnectionConfigurationDto,
    SshAuthenticationMethodDto, SshConnectionConfigurationDto, WebDavAuthenticationSchemeDto,
    WebDavConnectionConfigurationDto,
};
use std::time::Duration;

pub(crate) struct ConnectionFacade {
    connections: Arc<ConnectionService<JsonFileConnectionRepository>>,
    ssh_connections: Arc<fm_ssh::SshConnectionManager>,
    /// Resolves a connection's jump chain for the host-key probe (task 0505).
    ssh_resolver: Arc<super::ssh::SshResolver>,
}

impl ConnectionFacade {
    pub(crate) fn new(
        connections: Arc<ConnectionService<JsonFileConnectionRepository>>,
        ssh_connections: Arc<fm_ssh::SshConnectionManager>,
        ssh_resolver: Arc<super::ssh::SshResolver>,
    ) -> Self {
        Self {
            connections,
            ssh_connections,
            ssh_resolver,
        }
    }

    /// Probes the host key of the first hop in `profile`'s chain that is not trusted yet, else
    /// the connection's own host. Also gives the profile the key belongs to.
    async fn probe_chain(
        &self,
        profile: &ConnectionProfile,
    ) -> Result<(fm_ssh::ProbedHostKey, ConnectionProfile), ApplicationError> {
        let configuration = ssh_configuration_of(profile)?;
        let target = ssh_target_of(profile)?;
        let jump = self
            .ssh_resolver
            .jump_for(profile.id, configuration)
            .await
            .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
        let probed = self
            .ssh_connections
            .probe_host_key_chain(&profile.id.to_string(), &target, jump.as_deref())
            .await
            .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
        let owner = if probed.known_hosts_key == profile.id.to_string() {
            profile.clone()
        } else {
            let hop: ConnectionId = probed.known_hosts_key.parse().map_err(|_| {
                ApplicationError::PlatformOperationFailed(probed.known_hosts_key.clone())
            })?;
            self.connections.get(hop).await?
        };
        Ok((probed, owner))
    }

    /// Lists every stored connection profile with its current runtime status.
    pub(crate) async fn list_connections(&self) -> Result<Vec<ConnectionDto>, ApplicationError> {
        let profiles = self.connections.list().await?;
        let mut dtos = Vec::with_capacity(profiles.len());
        for profile in profiles {
            let status = self.connections.status(profile.id).await?;
            let last_error = self.connections.last_error(profile.id).await?;
            dtos.push(connection_dto(profile, status, last_error));
        }
        Ok(dtos)
    }

    /// Loads a single connection profile with its current runtime status.
    pub(crate) async fn get_connection(&self, id: Uuid) -> Result<ConnectionDto, ApplicationError> {
        let connection_id: ConnectionId = id.into();
        let profile = self.connections.get(connection_id).await?;
        let status = self.connections.status(connection_id).await?;
        let last_error = self.connections.last_error(connection_id).await?;
        Ok(connection_dto(profile, status, last_error))
    }

    /// Creates and persists a new connection profile.
    pub(crate) async fn create_connection(
        &self,
        request: CreateConnectionRequestDto,
    ) -> Result<ConnectionDto, ApplicationError> {
        let draft = connection_draft_from_create(&request);
        let profile = self.connections.create(draft).await?;
        let status = self.connections.status(profile.id).await?;
        let last_error = self.connections.last_error(profile.id).await?;
        Ok(connection_dto(profile, status, last_error))
    }

    /// Updates an existing connection profile, optionally replacing its
    /// stored credential.
    pub(crate) async fn update_connection(
        &self,
        id: Uuid,
        request: UpdateConnectionRequestDto,
    ) -> Result<ConnectionDto, ApplicationError> {
        let connection_id: ConnectionId = id.into();
        let draft = connection_draft_from_update(&request);
        let profile = self.connections.update(connection_id, draft).await?;
        let status = self.connections.status(connection_id).await?;
        let last_error = self.connections.last_error(connection_id).await?;
        Ok(connection_dto(profile, status, last_error))
    }

    /// Deletes a connection profile and its stored credential, if any.
    pub(crate) async fn delete_connection(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.connections.delete(id.into()).await?;
        Ok(())
    }

    /// Attempts to connect.
    pub(crate) async fn connect_connection(
        &self,
        id: Uuid,
    ) -> Result<ConnectionDto, ApplicationError> {
        let connection_id: ConnectionId = id.into();
        let status = self.connections.connect(connection_id).await?;
        let profile = self.connections.get(connection_id).await?;
        let last_error = self.connections.last_error(connection_id).await?;
        Ok(connection_dto(profile, status, last_error))
    }

    /// Marks a connection as disconnected.
    pub(crate) async fn disconnect_connection(
        &self,
        id: Uuid,
    ) -> Result<ConnectionDto, ApplicationError> {
        let connection_id: ConnectionId = id.into();
        let status = self.connections.disconnect(connection_id).await?;
        let profile = self.connections.get(connection_id).await?;
        let last_error = self.connections.last_error(connection_id).await?;
        Ok(connection_dto(profile, status, last_error))
    }

    /// Checks whether a connection's configuration and credential are usable
    /// without changing its tracked status.
    pub(crate) async fn test_connection(
        &self,
        id: Uuid,
    ) -> Result<ConnectionDto, ApplicationError> {
        let connection_id: ConnectionId = id.into();
        let status = self.connections.test(connection_id).await?;
        let profile = self.connections.get(connection_id).await?;
        let last_error = self.connections.last_error(connection_id).await?;
        Ok(connection_dto(profile, status, last_error))
    }

    /// Probes an SSH connection's currently presented host key without
    /// authenticating.
    pub(crate) async fn probe_ssh_host_key(
        &self,
        id: Uuid,
    ) -> Result<fm_transport_dto::HostKeyProbeDto, ApplicationError> {
        let connection_id: ConnectionId = id.into();
        let profile = self.connections.get(connection_id).await?;
        let (probed, owner) = self.probe_chain(&profile).await?;
        let hop = (owner.id != profile.id).then(|| HostKeyHopDto {
            connection_id: owner.id.into(),
            name: owner.name.clone(),
        });
        Ok(host_key_probe_dto(probed.verification, hop))
    }

    /// What importing the hosts of the config file at `path` would do (task 0505).
    pub(crate) async fn preview_ssh_config_import(
        &self,
        path: std::path::PathBuf,
    ) -> Result<fm_transport_dto::SshConfigPreviewDto, ApplicationError> {
        use super::ssh_config_import as import;
        let connections = self.list_connections().await?;
        let source = path.display().to_string();
        let hosts = tokio::task::spawn_blocking({
            let path = path.clone();
            move || import::read_hosts(&path)
        })
        .await
        .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
        Ok(import::preview(
            source,
            hosts.is_some(),
            hosts.as_deref().unwrap_or_default(),
            &connections,
        ))
    }

    /// Creates or updates a saved connection for each wanted alias of the config at `path`.
    /// An existing connection of that name keeps its authentication and secret.
    pub(crate) async fn import_ssh_config(
        &self,
        path: std::path::PathBuf,
        aliases: Vec<String>,
    ) -> Result<fm_transport_dto::SshConfigImportResultDto, ApplicationError> {
        use super::ssh_config_import as import;
        let preview = self.preview_ssh_config_import(path).await?;
        let (planned, missing) = import::plan(preview, &aliases);
        let existing = self.list_connections().await?;
        let mut ids: std::collections::HashMap<String, Uuid> = existing
            .iter()
            .filter(|connection| import::is_ssh(connection))
            .map(|connection| (connection.name.clone(), connection.id))
            .collect();
        let (mut created, mut updated) = (0_u32, 0_u32);

        // First every host without its jump host, so each alias has an id; then the jumps.
        for planned_host in &planned {
            let host = &planned_host.host;
            let id = match existing_of(&existing, host.existing_connection_id) {
                Some(current) => {
                    let ConnectionConfigurationDto::Ssh(mut ssh) = current.configuration.clone()
                    else {
                        continue;
                    };
                    apply_host(&mut ssh, host);
                    self.update_connection(
                        current.id,
                        UpdateConnectionRequestDto {
                            name: current.name.clone(),
                            kind: current.kind,
                            configuration: ConnectionConfigurationDto::Ssh(ssh),
                            secret: None,
                        },
                    )
                    .await?;
                    updated += 1;
                    current.id
                }
                None => {
                    let mut ssh = new_ssh_configuration();
                    apply_host(&mut ssh, host);
                    let secret = host.identity_file.as_ref().map(|path| {
                        ConnectionSecretInputDto::PrivateKeyPath {
                            path: path.clone(),
                            passphrase: None,
                        }
                    });
                    if secret.is_some() {
                        ssh.authentication = SshAuthenticationMethodDto::PrivateKey;
                    }
                    let connection = self
                        .create_connection(CreateConnectionRequestDto {
                            name: host.alias.clone(),
                            kind: ConnectionKindDto::Ssh,
                            configuration: ConnectionConfigurationDto::Ssh(ssh),
                            secret,
                        })
                        .await?;
                    created += 1;
                    connection.id
                }
            };
            ids.insert(host.alias.clone(), id);
        }
        for planned_host in &planned {
            let host = &planned_host.host;
            let Some(jump_alias) = &host.jump else {
                continue;
            };
            let (Some(&id), Some(&jump_id)) = (ids.get(&host.alias), ids.get(jump_alias)) else {
                continue;
            };
            let current = self.get_connection(id).await?;
            let ConnectionConfigurationDto::Ssh(mut ssh) = current.configuration.clone() else {
                continue;
            };
            let jump = Some(jump_id.to_string());
            if ssh.jump == jump {
                continue;
            }
            ssh.jump = jump;
            self.update_connection(
                id,
                UpdateConnectionRequestDto {
                    name: current.name,
                    kind: current.kind,
                    configuration: ConnectionConfigurationDto::Ssh(ssh),
                    secret: None,
                },
            )
            .await?;
        }
        Ok(fm_transport_dto::SshConfigImportResultDto {
            created,
            updated,
            missing,
        })
    }

    /// Accepts (persists) a host-key fingerprint for an SSH connection after
    /// re-probing to confirm the host is still presenting the same key.
    pub(crate) async fn accept_ssh_host_key(
        &self,
        id: Uuid,
        fingerprint: String,
    ) -> Result<(), ApplicationError> {
        let connection_id: ConnectionId = id.into();
        let profile = self.connections.get(connection_id).await?;
        let (probed, owner) = self.probe_chain(&profile).await?;
        let (key, verification) = (probed.known_hosts_key, probed.verification);
        let presented = host_key_verification_fingerprint(&verification);
        if presented != fingerprint {
            return Err(ApplicationError::from(Rejection::new(
                reason::HOST_KEY_CHANGED,
                "the host key changed again since it was probed; re-probe before accepting",
            )));
        }
        if matches!(verification, HostKeyVerification::Unverified { .. })
            && matches!(
                ssh_configuration_of(&owner)?.host_key_policy,
                HostKeyPolicy::RequireKnownHost
            )
        {
            return Err(ApplicationError::from(Rejection::new(
                reason::KNOWN_HOST_REQUIRED,
                "this connection requires a pre-established known host key and does not accept first-time trust",
            )));
        }
        self.ssh_connections
            .known_hosts()
            .accept(&key, fingerprint)
            .await
            .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
        Ok(())
    }
}

fn connection_draft_from_create(request: &CreateConnectionRequestDto) -> ConnectionDraft {
    ConnectionDraft {
        name: request.name.clone(),
        kind: connection_kind_from_dto(request.kind),
        configuration: connection_configuration_from_dto(request.configuration.clone()),
        secret: request.secret.clone().map(secret_material_from_dto),
    }
}

fn connection_draft_from_update(request: &UpdateConnectionRequestDto) -> ConnectionDraft {
    ConnectionDraft {
        name: request.name.clone(),
        kind: connection_kind_from_dto(request.kind),
        configuration: connection_configuration_from_dto(request.configuration.clone()),
        secret: request.secret.clone().map(secret_material_from_dto),
    }
}

fn existing_of(connections: &[ConnectionDto], id: Option<Uuid>) -> Option<&ConnectionDto> {
    connections
        .iter()
        .find(|connection| Some(connection.id) == id)
}

/// A fresh SSH configuration for an imported host: the agent logs in unless a key is named.
fn new_ssh_configuration() -> SshConnectionConfigurationDto {
    SshConnectionConfigurationDto {
        host: String::new(),
        port: 22,
        username: String::new(),
        start_path: None,
        authentication: SshAuthenticationMethodDto::Agent,
        host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
        keepalive_seconds: None,
        jump: None,
        certificate_file: None,
        allow_server_commands: false,
    }
}

/// What a re-import takes from the config file; everything else stays as the person set it.
fn apply_host(ssh: &mut SshConnectionConfigurationDto, host: &fm_transport_dto::SshConfigHostDto) {
    ssh.host = host.host.clone();
    ssh.port = host.port;
    ssh.username = host.user.clone();
    ssh.certificate_file = host.certificate_file.clone();
}

fn ssh_configuration_of(
    profile: &ConnectionProfile,
) -> Result<&SshConnectionConfiguration, ApplicationError> {
    match &profile.configuration {
        ConnectionConfiguration::Ssh(configuration) => Ok(configuration),
        _ => Err(ApplicationError::from(Rejection::new(
            reason::NOT_SSH_CONNECTION,
            "connection is not an SSH connection",
        ))),
    }
}

fn ssh_target_of(profile: &ConnectionProfile) -> Result<SshConnectTarget, ApplicationError> {
    let configuration = ssh_configuration_of(profile)?;
    Ok(SshConnectTarget {
        host: configuration.host.clone(),
        port: configuration.port,
        username: configuration.username.clone(),
    })
}

fn host_key_verification_fingerprint(verification: &HostKeyVerification) -> String {
    match verification {
        HostKeyVerification::Trusted { fingerprint }
        | HostKeyVerification::Unverified { fingerprint }
        | HostKeyVerification::Mismatch { fingerprint, .. } => fingerprint.clone(),
    }
}

fn host_key_probe_dto(
    verification: HostKeyVerification,
    hop: Option<HostKeyHopDto>,
) -> HostKeyProbeDto {
    match verification {
        HostKeyVerification::Trusted { fingerprint } => {
            HostKeyProbeDto::Trusted { fingerprint, hop }
        }
        HostKeyVerification::Unverified { fingerprint } => {
            HostKeyProbeDto::Unverified { fingerprint, hop }
        }
        HostKeyVerification::Mismatch {
            fingerprint,
            expected_fingerprint,
        } => HostKeyProbeDto::Mismatch {
            fingerprint,
            expected_fingerprint,
            hop,
        },
    }
}

// --- Conversions (folded from `connection_dto`) ---

pub(crate) fn connection_kind_from_dto(kind: ConnectionKindDto) -> ConnectionKind {
    match kind {
        ConnectionKindDto::Ssh => ConnectionKind::Ssh,
        ConnectionKindDto::Ftp => ConnectionKind::Ftp,
        ConnectionKindDto::Ftps => ConnectionKind::Ftps,
        ConnectionKindDto::OneDrive => ConnectionKind::OneDrive,
        ConnectionKindDto::WebDav => ConnectionKind::WebDav,
        ConnectionKindDto::S3 => ConnectionKind::S3,
        ConnectionKindDto::Smb => ConnectionKind::Smb,
    }
}

fn connection_kind_to_dto(kind: ConnectionKind) -> ConnectionKindDto {
    match kind {
        ConnectionKind::Ssh => ConnectionKindDto::Ssh,
        ConnectionKind::Ftp => ConnectionKindDto::Ftp,
        ConnectionKind::Ftps => ConnectionKindDto::Ftps,
        ConnectionKind::OneDrive => ConnectionKindDto::OneDrive,
        ConnectionKind::WebDav => ConnectionKindDto::WebDav,
        ConnectionKind::S3 => ConnectionKindDto::S3,
        ConnectionKind::Smb => ConnectionKindDto::Smb,
    }
}

pub(crate) fn connection_status_to_dto(status: ConnectionStatus) -> ConnectionStatusDto {
    match status {
        ConnectionStatus::Disconnected => ConnectionStatusDto::Disconnected,
        ConnectionStatus::Connecting => ConnectionStatusDto::Connecting,
        ConnectionStatus::Connected => ConnectionStatusDto::Connected,
        ConnectionStatus::Reconnecting => ConnectionStatusDto::Reconnecting,
        ConnectionStatus::AuthenticationRequired => ConnectionStatusDto::AuthenticationRequired,
        ConnectionStatus::HostKeyUnverified => ConnectionStatusDto::HostKeyUnverified,
        ConnectionStatus::HostKeyMismatch => ConnectionStatusDto::HostKeyMismatch,
        ConnectionStatus::Failed => ConnectionStatusDto::Failed,
    }
}

fn ssh_authentication_from_dto(method: SshAuthenticationMethodDto) -> SshAuthenticationMethod {
    match method {
        SshAuthenticationMethodDto::Password => SshAuthenticationMethod::Password,
        SshAuthenticationMethodDto::PrivateKey => SshAuthenticationMethod::PrivateKey,
        SshAuthenticationMethodDto::Agent => SshAuthenticationMethod::Agent,
        SshAuthenticationMethodDto::KeyboardInteractive => {
            SshAuthenticationMethod::KeyboardInteractive
        }
    }
}

fn ssh_authentication_to_dto(method: SshAuthenticationMethod) -> SshAuthenticationMethodDto {
    match method {
        SshAuthenticationMethod::Password => SshAuthenticationMethodDto::Password,
        SshAuthenticationMethod::PrivateKey => SshAuthenticationMethodDto::PrivateKey,
        SshAuthenticationMethod::Agent => SshAuthenticationMethodDto::Agent,
        SshAuthenticationMethod::KeyboardInteractive => {
            SshAuthenticationMethodDto::KeyboardInteractive
        }
    }
}

fn host_key_policy_from_dto(policy: HostKeyPolicyDto) -> HostKeyPolicy {
    match policy {
        HostKeyPolicyDto::PromptOnFirstUse => HostKeyPolicy::PromptOnFirstUse,
        HostKeyPolicyDto::RequireKnownHost => HostKeyPolicy::RequireKnownHost,
    }
}

fn host_key_policy_to_dto(policy: HostKeyPolicy) -> HostKeyPolicyDto {
    match policy {
        HostKeyPolicy::PromptOnFirstUse => HostKeyPolicyDto::PromptOnFirstUse,
        HostKeyPolicy::RequireKnownHost => HostKeyPolicyDto::RequireKnownHost,
    }
}

fn webdav_authentication_from_dto(
    scheme: WebDavAuthenticationSchemeDto,
) -> WebDavAuthenticationScheme {
    match scheme {
        WebDavAuthenticationSchemeDto::Basic => WebDavAuthenticationScheme::Basic,
        WebDavAuthenticationSchemeDto::Digest => WebDavAuthenticationScheme::Digest,
    }
}

fn webdav_authentication_to_dto(
    scheme: WebDavAuthenticationScheme,
) -> WebDavAuthenticationSchemeDto {
    match scheme {
        WebDavAuthenticationScheme::Basic => WebDavAuthenticationSchemeDto::Basic,
        WebDavAuthenticationScheme::Digest => WebDavAuthenticationSchemeDto::Digest,
    }
}

fn onedrive_drive_type_from_dto(drive_type: OneDriveDriveTypeDto) -> OneDriveDriveType {
    match drive_type {
        OneDriveDriveTypeDto::Personal => OneDriveDriveType::Personal,
        OneDriveDriveTypeDto::Business => OneDriveDriveType::Business,
        OneDriveDriveTypeDto::DocumentLibrary => OneDriveDriveType::DocumentLibrary,
        OneDriveDriveTypeDto::Unknown => OneDriveDriveType::Unknown,
    }
}

fn onedrive_drive_type_to_dto(drive_type: OneDriveDriveType) -> OneDriveDriveTypeDto {
    match drive_type {
        OneDriveDriveType::Personal => OneDriveDriveTypeDto::Personal,
        OneDriveDriveType::Business => OneDriveDriveTypeDto::Business,
        OneDriveDriveType::DocumentLibrary => OneDriveDriveTypeDto::DocumentLibrary,
        OneDriveDriveType::Unknown => OneDriveDriveTypeDto::Unknown,
    }
}

pub(crate) fn connection_configuration_from_dto(
    configuration: ConnectionConfigurationDto,
) -> ConnectionConfiguration {
    match configuration {
        ConnectionConfigurationDto::Ssh(config) => {
            ConnectionConfiguration::Ssh(SshConnectionConfiguration {
                host: config.host,
                port: config.port,
                username: config.username,
                start_path: config.start_path,
                authentication: ssh_authentication_from_dto(config.authentication),
                host_key_policy: host_key_policy_from_dto(config.host_key_policy),
                keepalive: config.keepalive_seconds.map(Duration::from_secs),
                jump: config.jump.as_deref().and_then(|id| id.parse().ok()),
                certificate_file: config.certificate_file,
                allow_server_commands: config.allow_server_commands,
            })
        }
        ConnectionConfigurationDto::Ftp(config) => {
            ConnectionConfiguration::Ftp(FtpConnectionConfiguration {
                host: config.host,
                port: config.port,
                username: config.username,
                start_path: config.start_path,
                implicit_tls: config.implicit_tls,
            })
        }
        ConnectionConfigurationDto::Ftps(config) => {
            ConnectionConfiguration::Ftps(FtpConnectionConfiguration {
                host: config.host,
                port: config.port,
                username: config.username,
                start_path: config.start_path,
                implicit_tls: config.implicit_tls,
            })
        }
        ConnectionConfigurationDto::OneDrive(config) => {
            ConnectionConfiguration::OneDrive(OneDriveConnectionConfiguration {
                account_hint: config.account_hint,
                email: config.email,
                display_name: config.display_name,
                drive_type: config.drive_type.map(onedrive_drive_type_from_dto),
                drive: config
                    .drive
                    .map(|drive| fm_connections::OneDriveDriveSelection {
                        drive_id: drive.drive_id,
                        item_id: drive.item_id,
                        label: drive.label,
                    }),
            })
        }
        ConnectionConfigurationDto::WebDav(config) => {
            ConnectionConfiguration::WebDav(WebDavConnectionConfiguration {
                base_url: config.base_url,
                username: config.username,
                authentication: webdav_authentication_from_dto(config.authentication),
                path_prefix: config.path_prefix,
            })
        }
        ConnectionConfigurationDto::S3(config) => {
            ConnectionConfiguration::S3(S3ConnectionConfiguration {
                bucket: config.bucket,
                access_key_id: config.access_key_id,
                region: config.region,
                endpoint: config.endpoint,
                start_path: config.start_path,
            })
        }
        ConnectionConfigurationDto::Smb(config) => {
            ConnectionConfiguration::Smb(SmbConnectionConfiguration {
                server: config.server,
                share: config.share,
            })
        }
    }
}

fn connection_configuration_to_dto(
    configuration: &ConnectionConfiguration,
) -> ConnectionConfigurationDto {
    match configuration {
        ConnectionConfiguration::Ssh(config) => {
            ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
                host: config.host.clone(),
                port: config.port,
                username: config.username.clone(),
                start_path: config.start_path.clone(),
                authentication: ssh_authentication_to_dto(config.authentication),
                host_key_policy: host_key_policy_to_dto(config.host_key_policy),
                keepalive_seconds: config.keepalive.map(|duration| duration.as_secs()),
                jump: config.jump.map(|id| id.to_string()),
                certificate_file: config.certificate_file.clone(),
                allow_server_commands: config.allow_server_commands,
            })
        }
        ConnectionConfiguration::Ftp(config) => {
            ConnectionConfigurationDto::Ftp(FtpConnectionConfigurationDto {
                host: config.host.clone(),
                port: config.port,
                username: config.username.clone(),
                start_path: config.start_path.clone(),
                implicit_tls: config.implicit_tls,
            })
        }
        ConnectionConfiguration::Ftps(config) => {
            ConnectionConfigurationDto::Ftps(FtpConnectionConfigurationDto {
                host: config.host.clone(),
                port: config.port,
                username: config.username.clone(),
                start_path: config.start_path.clone(),
                implicit_tls: config.implicit_tls,
            })
        }
        ConnectionConfiguration::OneDrive(config) => {
            ConnectionConfigurationDto::OneDrive(OneDriveConnectionConfigurationDto {
                account_hint: config.account_hint.clone(),
                email: config.email.clone(),
                display_name: config.display_name.clone(),
                drive_type: config.drive_type.map(onedrive_drive_type_to_dto),
                drive: config.drive.as_ref().map(|drive| {
                    fm_transport_dto::OneDriveDriveSelectionDto {
                        drive_id: drive.drive_id.clone(),
                        item_id: drive.item_id.clone(),
                        label: drive.label.clone(),
                    }
                }),
            })
        }
        ConnectionConfiguration::WebDav(config) => {
            ConnectionConfigurationDto::WebDav(WebDavConnectionConfigurationDto {
                base_url: config.base_url.clone(),
                username: config.username.clone(),
                authentication: webdav_authentication_to_dto(config.authentication),
                path_prefix: config.path_prefix.clone(),
            })
        }
        ConnectionConfiguration::S3(config) => {
            ConnectionConfigurationDto::S3(S3ConnectionConfigurationDto {
                bucket: config.bucket.clone(),
                access_key_id: config.access_key_id.clone(),
                region: config.region.clone(),
                endpoint: config.endpoint.clone(),
                start_path: config.start_path.clone(),
            })
        }
        ConnectionConfiguration::Smb(config) => {
            ConnectionConfigurationDto::Smb(SmbConnectionConfigurationDto {
                server: config.server.clone(),
                share: config.share.clone(),
            })
        }
    }
}

pub(crate) fn secret_material_from_dto(secret: ConnectionSecretInputDto) -> SecretMaterial {
    match secret {
        ConnectionSecretInputDto::Password { password } => SecretMaterial::password(password),
        ConnectionSecretInputDto::PrivateKey { key, passphrase } => {
            SecretMaterial::private_key(key, passphrase)
        }
        ConnectionSecretInputDto::PrivateKeyPath { path, passphrase } => {
            SecretMaterial::private_key_path(path, passphrase)
        }
        ConnectionSecretInputDto::OAuthToken {
            access_token,
            refresh_token,
        } => SecretMaterial::oauth_token(access_token, refresh_token),
        ConnectionSecretInputDto::AccessKey {
            access_key_id,
            secret_access_key,
        } => SecretMaterial::access_key(access_key_id, secret_access_key),
    }
}

/// The connection's browsable root `Location` URI, for a kind whose saved
/// connection maps onto exactly one navigable virtual root (task 0110:
/// OneDrive's `onedrive://<connection-id>/` under the frontend's `CLOUD`
/// favourites group). Deliberately scoped to that need rather than
/// generalized to every kind: nothing here changes what SSH/FTP/S3/WebDAV
/// connections already expose.
fn root_location(kind: ConnectionKind, id: fm_connections::ConnectionId) -> Option<String> {
    match kind {
        ConnectionKind::OneDrive => Some(format!("onedrive://{id}/")),
        ConnectionKind::Ssh
        | ConnectionKind::Ftp
        | ConnectionKind::Ftps
        | ConnectionKind::WebDav
        | ConnectionKind::S3
        | ConnectionKind::Smb => None,
    }
}

/// Builds the response DTO for a profile, paired with its separately
/// tracked runtime [`ConnectionStatus`] (never persisted on the profile
/// itself) and the dialer's last failure message, if any (task 0104 -
/// `None` whenever `status` isn't `Failed`, see
/// [`fm_connections::ConnectionService::last_error`]).
pub(crate) fn connection_dto(
    profile: ConnectionProfile,
    status: ConnectionStatus,
    last_error: Option<String>,
) -> ConnectionDto {
    ConnectionDto {
        id: profile.id.into_inner(),
        name: profile.name,
        kind: connection_kind_to_dto(profile.kind),
        configuration: connection_configuration_to_dto(&profile.configuration),
        has_credential: profile.credential_ref.is_some(),
        status: connection_status_to_dto(status),
        root_location: root_location(profile.kind, profile.id),
        last_error,
        created_at: profile.created_at,
        updated_at: profile.updated_at,
    }
}

#[cfg(test)]
mod connection_dto_tests {
    use chrono::Utc;
    use fm_credentials::CredentialRef;
    use fm_transport_dto::{ConnectionConfigurationDto, ConnectionKindDto};

    use super::*;

    #[test]
    fn ssh_configuration_round_trips_through_dto_conversion() {
        let configuration = ConnectionConfiguration::Ssh(SshConnectionConfiguration {
            host: "example.test".to_owned(),
            port: 22,
            username: "erik".to_owned(),
            start_path: Some("/home/erik".to_owned()),
            authentication: SshAuthenticationMethod::PrivateKey,
            host_key_policy: HostKeyPolicy::RequireKnownHost,
            keepalive: Some(Duration::from_secs(45)),
            jump: None,
            certificate_file: None,
            allow_server_commands: false,
        });

        let dto = connection_configuration_to_dto(&configuration);
        let back = connection_configuration_from_dto(dto);

        assert_eq!(back, configuration);
    }

    #[test]
    fn onedrive_configuration_round_trips_through_dto_conversion_including_captured_identity() {
        let configuration = ConnectionConfiguration::OneDrive(OneDriveConnectionConfiguration {
            account_hint: Some("erik@example.test".to_owned()),
            email: Some("erik@example.test".to_owned()),
            display_name: Some("Erik Vullings".to_owned()),
            drive_type: Some(fm_connections::OneDriveDriveType::Business),
            drive: None,
        });

        let dto = connection_configuration_to_dto(&configuration);
        assert!(matches!(dto, ConnectionConfigurationDto::OneDrive(_)));
        let back = connection_configuration_from_dto(dto);

        assert_eq!(back, configuration);
    }

    #[test]
    fn onedrive_configuration_before_authorization_round_trips_with_every_field_absent() {
        let configuration =
            ConnectionConfiguration::OneDrive(OneDriveConnectionConfiguration::default());

        let dto = connection_configuration_to_dto(&configuration);
        let back = connection_configuration_from_dto(dto);

        assert_eq!(back, configuration);
    }

    #[test]
    fn webdav_configuration_round_trips_through_dto_conversion() {
        let configuration = ConnectionConfiguration::WebDav(WebDavConnectionConfiguration {
            base_url: "https://cloud.example.test/remote.php/dav/files/erik".to_owned(),
            username: "erik".to_owned(),
            authentication: WebDavAuthenticationScheme::Digest,
            path_prefix: Some("/Photos".to_owned()),
        });

        let dto = connection_configuration_to_dto(&configuration);
        let back = connection_configuration_from_dto(dto);

        assert_eq!(back, configuration);
    }

    #[test]
    fn connection_dto_reports_has_credential_from_the_profiles_reference() {
        let now = Utc::now();
        let profile = ConnectionProfile {
            id: fm_connections::ConnectionId::new(),
            name: "Home Server".to_owned(),
            kind: ConnectionKind::Ssh,
            configuration: ConnectionConfiguration::Ssh(SshConnectionConfiguration {
                host: "example.test".to_owned(),
                port: 22,
                username: "erik".to_owned(),
                start_path: Some("/home/erik".to_owned()),
                authentication: SshAuthenticationMethod::Password,
                host_key_policy: HostKeyPolicy::PromptOnFirstUse,
                keepalive: None,
                jump: None,
                certificate_file: None,
                allow_server_commands: false,
            }),
            credential_ref: Some(CredentialRef::new()),
            created_at: now,
            updated_at: now,
        };

        let dto = connection_dto(profile, ConnectionStatus::Connected, None);

        assert!(dto.has_credential);
        assert_eq!(dto.status, ConnectionStatusDto::Connected);
        assert_eq!(dto.kind, ConnectionKindDto::Ssh);
        assert!(matches!(
            dto.configuration,
            ConnectionConfigurationDto::Ssh(_)
        ));
        assert_eq!(
            dto.root_location, None,
            "only OneDrive currently exposes a root location"
        );
    }

    #[test]
    fn connection_dto_exposes_the_onedrive_root_location_for_frontend_cloud_navigation() {
        let now = Utc::now();
        let id = fm_connections::ConnectionId::new();
        let profile = ConnectionProfile {
            id,
            name: "My OneDrive".to_owned(),
            kind: ConnectionKind::OneDrive,
            configuration: ConnectionConfiguration::OneDrive(
                fm_connections::OneDriveConnectionConfiguration::default(),
            ),
            credential_ref: Some(CredentialRef::new()),
            created_at: now,
            updated_at: now,
        };

        let dto = connection_dto(profile, ConnectionStatus::Connected, None);

        assert_eq!(dto.root_location, Some(format!("onedrive://{id}/")));
        // Never a token, never anything else - purely the deterministic
        // `onedrive://<connection-id>/` scheme `fm_domain::Location` parses.
        assert!(
            fm_domain::Location::parse(dto.root_location.as_deref().unwrap()).is_ok(),
            "root_location must be a valid onedrive:// location"
        );
    }

    #[test]
    fn secret_material_from_dto_maps_every_variant() {
        assert_eq!(
            secret_material_from_dto(ConnectionSecretInputDto::Password {
                password: "hunter2".to_owned()
            }),
            SecretMaterial::password("hunter2")
        );
        assert_eq!(
            secret_material_from_dto(ConnectionSecretInputDto::PrivateKey {
                key: "key-bytes".to_owned(),
                passphrase: Some("pw".to_owned()),
            }),
            SecretMaterial::private_key("key-bytes", Some("pw".to_owned()))
        );
        assert_eq!(
            secret_material_from_dto(ConnectionSecretInputDto::PrivateKeyPath {
                path: "~/.ssh/id_tno".to_owned(),
                passphrase: Some("pw".to_owned()),
            }),
            SecretMaterial::private_key_path("~/.ssh/id_tno", Some("pw".to_owned()))
        );
        assert_eq!(
            secret_material_from_dto(ConnectionSecretInputDto::OAuthToken {
                access_token: "access".to_owned(),
                refresh_token: None,
            }),
            SecretMaterial::oauth_token("access", None)
        );
    }
}
