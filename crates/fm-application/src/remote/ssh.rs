//! Bridges `fm-connections`/`fm-credentials` into `fm-ssh`/`fm-vfs-sftp`'s
//! connection-agnostic types (task 0104).
//!
//! This is the one crate allowed to depend on all four: `fm-ssh` and
//! `fm-vfs-sftp` must not depend on `fm-connections`/`fm-credentials`
//! themselves (see their own crate docs - the workspace's layer-fitness test,
//! `fm-test-support`, would otherwise make it impossible for this same
//! service to both register [`fm_vfs_sftp::SftpFileSystemProvider`] *and*
//! wire an SSH dialer into `ConnectionService`), so the translation lives
//! here instead.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use async_trait::async_trait;
use fm_connections::{
    ConnectionConfiguration, ConnectionDialer, ConnectionError, ConnectionId, ConnectionProfile,
    ConnectionRepository, HostKeyPolicy, JsonFileConnectionRepository, SshAuthenticationMethod,
    SshConnectionConfiguration,
};
use fm_credentials::{CredentialStore, ResolvedCredential, SecretMaterial};
use fm_ssh::{
    MAX_JUMP_DEPTH, SshConnectTarget, SshConnectionManager, SshConnectionParameters, SshCredential,
    SshError, SshHostKeyPolicy, SshJump,
};
use fm_vfs::VfsError;
use fm_vfs_sftp::SshConnectionResolver;
use zeroize::Zeroizing;

/// Expands a leading `~`/`~/` to the current user's home directory, matching
/// how a shell (and `ssh`'s own `IdentityFile` handling) expands paths. Any
/// other path is returned unchanged.
fn expand_home(path: &str) -> PathBuf {
    let rest = match path.strip_prefix("~/") {
        Some(rest) => Some(rest),
        None if path == "~" => Some(""),
        None => None,
    };
    match rest {
        Some(rest) => dirs::home_dir()
            .map(|home| home.join(rest))
            .unwrap_or_else(|| PathBuf::from(path)),
        None => PathBuf::from(path),
    }
}

/// Translates a resolved SSH configuration + credential into `fm-ssh`'s
/// connection-agnostic parameters.
///
/// A [`SecretMaterial::PrivateKeyPath`] is read fresh from disk here (this
/// is always a local read on whichever host runs the backend - the local
/// machine for Tauri, or the fm-server host for browser mode, matching how
/// `ssh` itself reads an `IdentityFile`; the browser never sends key bytes).
///
/// `Err` carries a human-readable reason the credential could not be
/// resolved into usable SSH parameters (a shape mismatch, a missing
/// credential, or a key file that could not be read) - each caller maps that
/// into its own domain's "not usable" outcome
/// ([`ConnectionError::DialFailed`] for the dialer,
/// [`VfsError::Io`] for the VFS resolver).
async fn ssh_connection_parameters(
    configuration: &SshConnectionConfiguration,
    credential: Option<&ResolvedCredential>,
    jump: Option<Box<SshJump>>,
    prompter: Option<Arc<dyn fm_ssh::KeyboardInteractiveResponder>>,
) -> Result<SshConnectionParameters, String> {
    let ssh_credential = match configuration.authentication {
        SshAuthenticationMethod::Agent => SshCredential::Agent,
        SshAuthenticationMethod::KeyboardInteractive => match prompter {
            Some(responder) => SshCredential::KeyboardInteractive(responder),
            None => {
                return Err("this host cannot ask for keyboard-interactive answers".to_owned());
            }
        },
        SshAuthenticationMethod::Password => match credential.map(|resolved| &resolved.secret) {
            Some(SecretMaterial::Password { password }) => {
                SshCredential::Password(password.clone())
            }
            _ => {
                return Err(
                    "password authentication requires a stored password credential".to_owned(),
                );
            }
        },
        SshAuthenticationMethod::PrivateKey => match credential.map(|resolved| &resolved.secret) {
            Some(SecretMaterial::PrivateKey { key, passphrase }) => {
                let certificate =
                    read_certificate(configuration.certificate_file.as_deref(), None).await?;
                private_key_credential(key.clone(), passphrase.clone(), certificate)
            }
            Some(SecretMaterial::PrivateKeyPath { path, passphrase }) => {
                let resolved_path = expand_home(path);
                let key = read_private_key_file(&resolved_path).await?;
                let certificate = read_certificate(
                    configuration.certificate_file.as_deref(),
                    Some(&resolved_path),
                )
                .await?;
                private_key_credential(key, passphrase.clone(), certificate)
            }
            _ => {
                return Err(
                    "private-key authentication requires a stored key or key-file path".to_owned(),
                );
            }
        },
    };
    Ok(SshConnectionParameters {
        target: SshConnectTarget {
            host: configuration.host.clone(),
            port: configuration.port,
            username: configuration.username.clone(),
        },
        credential: ssh_credential,
        host_key_policy: match configuration.host_key_policy {
            HostKeyPolicy::PromptOnFirstUse => SshHostKeyPolicy::PromptOnFirstUse,
            HostKeyPolicy::RequireKnownHost => SshHostKeyPolicy::RequireKnownHost,
        },
        keepalive: configuration.keepalive,
        jump,
    })
}

fn private_key_credential(
    key: Zeroizing<String>,
    passphrase: Option<Zeroizing<String>>,
    certificate: Option<String>,
) -> SshCredential {
    match certificate {
        Some(certificate) => SshCredential::PrivateKeyWithCertificate {
            key,
            passphrase,
            certificate,
        },
        None => SshCredential::PrivateKey { key, passphrase },
    }
}

/// The user certificate to present with a key: the configured file, else `<key>-cert.pub`
/// beside a key file when one exists (what `ssh` does), else none.
async fn read_certificate(
    configured: Option<&str>,
    key_file: Option<&Path>,
) -> Result<Option<String>, String> {
    let path = match (configured, key_file) {
        (Some(configured), _) => expand_home(configured),
        (None, Some(key_file)) => {
            let mut name = key_file.as_os_str().to_owned();
            name.push("-cert.pub");
            let candidate = PathBuf::from(name);
            if !candidate.is_file() {
                return Ok(None);
            }
            candidate
        }
        (None, None) => return Ok(None),
    };
    tokio::fs::read_to_string(&path)
        .await
        .map(Some)
        .map_err(|error| format!("could not read certificate {}: {error}", path.display()))
}

/// Reads a private key file from disk, matching `ssh`'s own `IdentityFile`
/// behavior: read fresh on every dial, never cached or stored at rest.
async fn read_private_key_file(path: &Path) -> Result<Zeroizing<String>, String> {
    tokio::fs::read_to_string(path)
        .await
        .map(Zeroizing::new)
        .map_err(|error| {
            format!(
                "could not read private key file {}: {error}",
                path.display()
            )
        })
}

/// Maps an `fm-ssh` failure onto the matching [`ConnectionError`], keeping
/// host-key states distinguishable from a generic dial failure (spec §6.4,
/// task 0104).
fn map_ssh_error(error: SshError) -> ConnectionError {
    match error {
        SshError::HostKeyUnverified { fingerprint } => {
            ConnectionError::HostKeyUnverified { fingerprint }
        }
        SshError::HostKeyMismatch {
            fingerprint,
            expected_fingerprint,
        } => ConnectionError::HostKeyMismatch {
            fingerprint,
            expected_fingerprint,
        },
        other => ConnectionError::DialFailed(other.to_string()),
    }
}

/// [`ConnectionDialer`] for [`fm_connections::ConnectionKind::Ssh`] (task
/// 0104).
///
/// Attempts a real connect + authenticate + host-key-verify without keeping
/// the resulting session - a live browsing session is instead established
/// lazily by [`fm_vfs_sftp::SftpFileSystemProvider`] through the same
/// [`SshConnectionManager`], keyed identically (by connection id text), so a
/// successful `connect`/`test` call and a subsequent browse share the same
/// pooled session rather than dialing twice.
pub(crate) struct SshDialer {
    connections: Arc<SshConnectionManager>,
    /// Resolves the jump hosts a connection names.
    jumps: Arc<SshResolver>,
}

impl SshDialer {
    pub(crate) fn new(connections: Arc<SshConnectionManager>, jumps: Arc<SshResolver>) -> Self {
        Self { connections, jumps }
    }
}

#[async_trait]
impl ConnectionDialer for SshDialer {
    async fn dial(
        &self,
        profile: &ConnectionProfile,
        credential: Option<&ResolvedCredential>,
    ) -> Result<(), ConnectionError> {
        let ConnectionConfiguration::Ssh(configuration) = &profile.configuration else {
            return Err(ConnectionError::Invalid(vec![]));
        };
        let jump = self
            .jumps
            .jump_for(profile.id, configuration)
            .await
            .map_err(|error| ConnectionError::DialFailed(error.to_string()))?;
        let params = ssh_connection_parameters(
            configuration,
            credential,
            jump,
            self.jumps.prompter_for(profile.id),
        )
        .await
        .map_err(ConnectionError::DialFailed)?;
        self.connections
            .verify_connectivity(&profile.id.to_string(), &params)
            .await
            .map_err(map_ssh_error)
    }
}

/// [`SshConnectionResolver`] for [`fm_vfs_sftp::SftpFileSystemProvider`]
/// (task 0104).
///
/// Looks up the `ConnectionProfile` and resolves its credential directly,
/// through a second, independent [`JsonFileConnectionRepository`] rooted at
/// the same directory `fm-application` itself uses - safe to construct
/// separately since the repository is a stateless, file-per-connection store
/// with no in-memory cache that a second instance could desynchronize from.
pub(crate) struct SshResolver {
    repository: JsonFileConnectionRepository,
    credential_store: Arc<dyn CredentialStore>,
    /// Asks the person for keyboard-interactive answers (task 0505).
    prompts: Option<Arc<super::ssh_prompts::SshPromptBroker>>,
}

impl SshResolver {
    pub(crate) fn new(
        repository: JsonFileConnectionRepository,
        credential_store: Arc<dyn CredentialStore>,
    ) -> Self {
        Self {
            repository,
            credential_store,
            prompts: None,
        }
    }

    /// Lets connections that log in with keyboard-interactive ask the person through `prompts`.
    pub(crate) fn with_prompts(
        mut self,
        prompts: Arc<super::ssh_prompts::SshPromptBroker>,
    ) -> Self {
        self.prompts = Some(prompts);
        self
    }

    fn prompter_for(
        &self,
        id: ConnectionId,
    ) -> Option<Arc<dyn fm_ssh::KeyboardInteractiveResponder>> {
        self.prompts
            .as_ref()
            .map(|broker| broker.responder(id.into_inner()))
    }
}

impl SshResolver {
    /// The parameters of `id` with its whole jump chain, refusing a loop or a chain longer than
    /// [`MAX_JUMP_DEPTH`].
    fn parameters_for<'a>(
        &'a self,
        id: ConnectionId,
        chain: &'a [ConnectionId],
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<SshConnectionParameters, VfsError>> + Send + 'a,
        >,
    > {
        Box::pin(async move {
            let location = format!("sftp://{id}");
            let profile = self
                .repository
                .load(id)
                .await
                .map_err(|error| VfsError::Io {
                    message: error.to_string(),
                })?
                .ok_or_else(|| VfsError::NotFound {
                    location: location.clone(),
                })?;
            let ConnectionConfiguration::Ssh(configuration) = &profile.configuration else {
                return Err(VfsError::InvalidLocation { location });
            };
            let credential = match &profile.credential_ref {
                Some(reference) => Some(
                    self.credential_store
                        .resolve(reference)
                        .await
                        .map_err(|_| VfsError::CredentialRequired)?,
                ),
                None => None,
            };
            let mut seen = chain.to_vec();
            seen.push(id);
            let jump = self.jump_in_chain(configuration, &seen).await?;
            ssh_connection_parameters(
                configuration,
                credential.as_ref(),
                jump,
                self.prompter_for(id),
            )
            .await
            .map_err(|message| VfsError::Io { message })
        })
    }

    /// The jump host `configuration` names, resolved with its own chain. `own_id` is the
    /// connection the configuration belongs to, so a connection that names itself is caught.
    pub(crate) async fn jump_for(
        &self,
        own_id: ConnectionId,
        configuration: &SshConnectionConfiguration,
    ) -> Result<Option<Box<SshJump>>, VfsError> {
        self.jump_in_chain(configuration, &[own_id]).await
    }

    async fn jump_in_chain(
        &self,
        configuration: &SshConnectionConfiguration,
        chain: &[ConnectionId],
    ) -> Result<Option<Box<SshJump>>, VfsError> {
        let Some(jump) = configuration.jump else {
            return Ok(None);
        };
        if chain.contains(&jump) {
            return Err(VfsError::Io {
                message: "the jump hosts of this connection lead back to itself".to_owned(),
            });
        }
        if chain.len() > MAX_JUMP_DEPTH {
            return Err(VfsError::Io {
                message: format!("more than {MAX_JUMP_DEPTH} jump hosts in a chain"),
            });
        }
        let parameters = self.parameters_for(jump, chain).await?;
        Ok(Some(Box::new(SshJump {
            known_hosts_key: jump.to_string(),
            parameters,
        })))
    }
}

#[async_trait]
impl SshConnectionResolver for SshResolver {
    async fn resolve(&self, connection_id: &str) -> Result<SshConnectionParameters, VfsError> {
        let location = format!("sftp://{connection_id}");
        let id = ConnectionId::from_str(connection_id).map_err(|_| VfsError::InvalidLocation {
            location: location.clone(),
        })?;
        self.parameters_for(id, &[]).await
    }

    async fn allows_server_commands(&self, connection_id: &str) -> bool {
        let Ok(id) = ConnectionId::from_str(connection_id) else {
            return false;
        };
        match self.repository.load(id).await {
            Ok(Some(profile)) => matches!(
                &profile.configuration,
                ConnectionConfiguration::Ssh(configuration) if configuration.allow_server_commands
            ),
            _ => false,
        }
    }
}
