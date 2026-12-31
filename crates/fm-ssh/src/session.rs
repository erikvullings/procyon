//! One authenticated SSH session and lazily-opened SFTP subsystem (task
//! 0104).

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use russh::client::{self, AuthResult};
#[cfg(unix)]
use russh::keys::PublicKey;
#[cfg(unix)]
use russh::keys::agent::AgentIdentity;
#[cfg(unix)]
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh_sftp::client::rawsession::Limits as RawLimits;
use russh_sftp::client::{RawSftpSession, SftpSession};
use tokio::sync::Mutex as AsyncMutex;

use crate::error::SshError;
use crate::exec::{ExecLimits, ExecOutput, ExecStream, collect};
use crate::fingerprint::fingerprint_of;
use crate::known_hosts::{HostKeyVerification, KnownHostsStore, verify_host_key};
use crate::shell::{RemoteShellChannel, shell_quote};
use crate::types::{SshConnectTarget, SshConnectionParameters, SshCredential};

/// Bytes a server may send on one channel before waiting for us (flow-control window).
const CHANNEL_WINDOW: u32 = 32 * 1024 * 1024;

/// SFTP channels used for transfers per session, beside the one for listings and metadata.
pub(crate) const TRANSFER_CHANNELS: usize = 3;

/// How long a connection attempt (transport + host-key exchange) may take
/// before it is treated as failed (spec §6.8 "timeouts").
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// A host key found by a probe and the known-hosts entry it was checked against: the connection's
/// own key, or a jump host's when that hop is the first one not yet trusted (task 0505).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbedHostKey {
    /// The known-hosts key the verification belongs to (a connection id's text).
    pub known_hosts_key: String,
    /// What the host presented compared with what is stored.
    pub verification: HostKeyVerification,
}

/// An authenticated SSH session, with a lazily-opened, cached SFTP
/// subsystem.
pub struct SshSession {
    handle: client::Handle<ClientHandler>,
    sftp: AsyncMutex<Option<Arc<SftpSession>>>,
    /// Extra SFTP channels for file transfers, opened on demand (task 0504). An SFTP server
    /// answers one channel's requests in order, so listings and metadata calls on [`Self::sftp`]
    /// never wait behind a transfer here, and transfers do not wait behind each other.
    transfer_channels: AsyncMutex<Vec<Arc<SftpSession>>>,
    next_transfer: std::sync::atomic::AtomicUsize,
    /// The session this one is tunnelled through (task 0505). Held so the tunnel lives exactly
    /// as long as this session does.
    _via: Option<Arc<SshSession>>,
}

impl std::fmt::Debug for SshSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshSession")
            .field("is_closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

impl SshSession {
    /// Establishes a new authenticated SSH session, verifying the host key
    /// through `known_hosts` under `known_hosts_key` (spec §6.4).
    ///
    /// Never auto-accepts an unverified or changed host key: both are
    /// reported as a distinct [`SshError`] variant before any credential is
    /// even sent, and no entry is written to `known_hosts` by this call -
    /// only [`crate::KnownHostsStore::accept`] does that, and only a caller
    /// explicitly invokes it.
    pub async fn connect(
        params: &SshConnectionParameters,
        known_hosts: Arc<dyn KnownHostsStore>,
        known_hosts_key: &str,
    ) -> Result<Self, SshError> {
        Self::connect_at_depth(params, known_hosts, known_hosts_key, 0).await
    }

    /// Connects through the chain of `params.jump` hops, each verified under its own
    /// known-hosts key (`ProxyJump`, task 0505).
    fn connect_at_depth<'a>(
        params: &'a SshConnectionParameters,
        known_hosts: Arc<dyn KnownHostsStore>,
        known_hosts_key: &'a str,
        depth: usize,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Self, SshError>> + Send + 'a>>
    {
        Box::pin(async move {
            let via = match &params.jump {
                None => None,
                Some(_) if depth >= crate::types::MAX_JUMP_DEPTH => {
                    return Err(SshError::Connect {
                        host: params.target.host.clone(),
                        port: params.target.port,
                        message: format!(
                            "more than {} jump hosts in a chain",
                            crate::types::MAX_JUMP_DEPTH
                        ),
                    });
                }
                Some(jump) => Some(Arc::new(
                    Self::connect_at_depth(
                        &jump.parameters,
                        known_hosts.clone(),
                        &jump.known_hosts_key,
                        depth + 1,
                    )
                    .await?,
                )),
            };
            let mut handle = establish_transport(
                &params.target,
                params.keepalive,
                known_hosts,
                known_hosts_key,
                via.as_deref(),
            )
            .await?
            .handle;

            authenticate(&mut handle, &params.target.username, &params.credential).await?;

            Ok(Self {
                handle,
                sftp: AsyncMutex::new(None),
                transfer_channels: AsyncMutex::new(Vec::new()),
                next_transfer: std::sync::atomic::AtomicUsize::new(0),
                _via: via,
            })
        })
    }

    /// Connects and verifies the host key only, without authenticating, then
    /// immediately disconnects (spec §6.4's explicit host-key confirmation
    /// flow, used before a caller necessarily has a working credential).
    ///
    /// Unlike [`Self::connect`], an unverified or changed host key is not an
    /// error here - it *is* the answer to "what is this host presenting
    /// right now", returned as [`HostKeyVerification::Unverified`]/
    /// [`HostKeyVerification::Mismatch`]. `Err` is reserved for a genuine
    /// transport failure (unreachable host, timeout).
    pub async fn probe_host_key(
        target: &SshConnectTarget,
        known_hosts: Arc<dyn KnownHostsStore>,
        known_hosts_key: &str,
    ) -> Result<HostKeyVerification, SshError> {
        Self::probe_chain(target, None, known_hosts, known_hosts_key)
            .await
            .map(|probed| probed.verification)
    }

    /// Probes the host key of `target` reached through `jump` (task 0505), after probing every
    /// hop in front of it: the first hop whose key is not yet trusted is the answer, named by
    /// its known-hosts key, because only that key can be confirmed next. A trusted hop is logged
    /// in to (the next hop can only be reached through it) before the following key is probed.
    pub fn probe_chain<'a>(
        target: &'a SshConnectTarget,
        jump: Option<&'a crate::types::SshJump>,
        known_hosts: Arc<dyn KnownHostsStore>,
        known_hosts_key: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ProbedHostKey, SshError>> + Send + 'a>,
    > {
        Box::pin(async move {
            let via = match jump {
                None => None,
                Some(jump) => {
                    let hop = Self::probe_chain(
                        &jump.parameters.target,
                        jump.parameters.jump.as_deref(),
                        known_hosts.clone(),
                        &jump.known_hosts_key,
                    )
                    .await?;
                    if !matches!(hop.verification, HostKeyVerification::Trusted { .. }) {
                        return Ok(hop);
                    }
                    Some(Arc::new(
                        Self::connect_at_depth(
                            &jump.parameters,
                            known_hosts.clone(),
                            &jump.known_hosts_key,
                            1,
                        )
                        .await?,
                    ))
                }
            };
            Self::probe_transport(target, via.as_deref(), known_hosts, known_hosts_key).await
        })
    }

    async fn probe_transport(
        target: &SshConnectTarget,
        via: Option<&SshSession>,
        known_hosts: Arc<dyn KnownHostsStore>,
        known_hosts_key: &str,
    ) -> Result<ProbedHostKey, SshError> {
        let probed = |verification| ProbedHostKey {
            known_hosts_key: known_hosts_key.to_owned(),
            verification,
        };
        match establish_transport(target, None, known_hosts, known_hosts_key, via).await {
            Ok(established) => {
                let _ = established
                    .handle
                    .disconnect(
                        russh::Disconnect::ByApplication,
                        "host-key probe complete",
                        "en",
                    )
                    .await;
                Ok(probed(established.verification))
            }
            Err(SshError::HostKeyUnverified { fingerprint }) => {
                Ok(probed(HostKeyVerification::Unverified { fingerprint }))
            }
            Err(SshError::HostKeyMismatch {
                fingerprint,
                expected_fingerprint,
            }) => Ok(probed(HostKeyVerification::Mismatch {
                fingerprint,
                expected_fingerprint,
            })),
            Err(other) => Err(other),
        }
    }

    /// Whether the underlying transport has been closed (locally or by the
    /// peer). A dead session should be discarded and reconnected rather than
    /// reused.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// Returns the SFTP subsystem for this session, opening it on first use
    /// and reusing it for subsequent calls.
    pub async fn sftp(&self) -> Result<Arc<SftpSession>, SshError> {
        let mut guard = self.sftp.lock().await;
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.clone());
        }
        let sftp = self
            .open_sftp_channel(russh_sftp::client::Config::default())
            .await?;
        *guard = Some(sftp.clone());
        Ok(sftp)
    }

    async fn open_sftp_channel(
        &self,
        config: russh_sftp::client::Config,
    ) -> Result<Arc<SftpSession>, SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        let sftp = SftpSession::new_with_config(channel.into_stream(), config)
            .await
            .map_err(|error| SshError::Sftp(error.to_string()))?;
        Ok(Arc::new(sftp))
    }

    /// An SFTP channel for moving file data, kept apart from [`Self::sftp`] (listings and
    /// metadata). Up to [`TRANSFER_CHANNELS`] are opened, then handed out in turn.
    pub async fn sftp_transfer(&self) -> Result<Arc<SftpSession>, SshError> {
        let mut channels = self.transfer_channels.lock().await;
        if channels.len() < TRANSFER_CHANNELS {
            // Many writes in flight and a longer wait per reply: a transfer queues behind its own
            // data, not behind a dead server.
            let config = russh_sftp::client::Config {
                max_concurrent_writes: 32,
                request_timeout_secs: 60,
                ..russh_sftp::client::Config::default()
            };
            let sftp = self.open_sftp_channel(config).await?;
            channels.push(sftp.clone());
            return Ok(sftp);
        }
        let index = self
            .next_transfer
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            % channels.len();
        Ok(channels[index].clone())
    }

    /// Opens a fresh SFTP channel as a raw session, with the server's limits applied (task 0504).
    ///
    /// Unlike [`Self::sftp`] it is not cached: each call is its own channel, so a transfer using
    /// it never queues behind other requests, and the caller may keep many requests in flight
    /// (`RawSftpSession` methods take `&self`). Returns the session and the server's
    /// advertised maximum read length, when it sent one.
    pub async fn sftp_raw(&self) -> Result<(Arc<RawSftpSession>, Option<u64>), SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        let mut raw = RawSftpSession::new(channel.into_stream());
        // Every reply waits behind the read-ahead queued before it; the default 10 s took a
        // slow link for a dead one.
        raw.set_timeout(60);
        let version = raw
            .init()
            .await
            .map_err(|error| SshError::Sftp(error.to_string()))?;
        let mut max_read = None;
        if version
            .extensions
            .get("limits@openssh.com")
            .is_some_and(|v| v == "1")
            && let Ok(extension) = raw.limits().await
        {
            let limits = RawLimits::from(extension);
            max_read = limits.read_len;
            raw.set_limits(limits);
        }
        Ok((Arc::new(raw), max_read))
    }

    /// Copies the file at `source` to `destination` inside the server with the SFTP `copy-data`
    /// extension (OpenSSH 9.0 and later; task 0506), so no byte passes through this computer.
    /// `Ok(false)` when the server does not advertise the extension; the destination is then
    /// untouched. An existing destination is truncated.
    pub async fn sftp_copy_data(&self, source: &str, destination: &str) -> Result<bool, SshError> {
        use russh_sftp::protocol::{FileAttributes, OpenFlags, Packet, StatusCode};

        let sftp_error =
            |error: russh_sftp::client::error::Error| SshError::Sftp(error.to_string());
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        let raw = RawSftpSession::new(channel.into_stream());
        let version = raw.init().await.map_err(sftp_error)?;
        if !version.extensions.contains_key("copy-data") {
            return Ok(false);
        }
        let from = raw
            .open(source, OpenFlags::READ, FileAttributes::empty())
            .await
            .map_err(sftp_error)?
            .handle;
        let to = match raw
            .open(
                destination,
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
                FileAttributes::empty(),
            )
            .await
        {
            Ok(handle) => handle.handle,
            Err(error) => {
                let _ = raw.close(from).await;
                return Err(sftp_error(error));
            }
        };
        // Source handle, offset 0, length 0 (to the end), target handle, offset 0.
        let mut payload = Vec::new();
        for (handle, numbers) in [(&from, 2), (&to, 1)] {
            payload.extend_from_slice(&(handle.len() as u32).to_be_bytes());
            payload.extend_from_slice(handle.as_bytes());
            for _ in 0..numbers {
                payload.extend_from_slice(&0_u64.to_be_bytes());
            }
        }
        let result = raw.extended("copy-data", payload).await;
        let _ = raw.close(from).await;
        let _ = raw.close(to).await;
        match result.map_err(sftp_error)? {
            Packet::Status(status) if status.status_code == StatusCode::Ok => Ok(true),
            Packet::Status(status) => Err(SshError::Sftp(status.error_message)),
            _ => Err(SshError::Sftp("unexpected reply to copy-data".to_owned())),
        }
    }

    /// Starts `command` (one complete shell command line, built by the caller from fixed
    /// templates with quoted arguments) on a fresh exec channel and returns its output as it
    /// arrives. Dropping the stream closes the channel, which stops the process (task 0506).
    pub async fn exec_stream(&self, command: &str) -> Result<ExecStream, SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        channel
            .exec(true, command.as_bytes().to_vec())
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        Ok(ExecStream::new(channel))
    }

    /// Runs `command` to the end and collects its output, within `limits` and until
    /// `cancellation` fires (task 0506).
    pub async fn exec(
        &self,
        command: &str,
        limits: ExecLimits,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<ExecOutput, SshError> {
        let stream = self.exec_stream(command).await?;
        collect(stream, limits, cancellation).await
    }

    /// Opens a new interactive remote shell channel (task 0105) with a PTY
    /// of the given `term`/`cols`/`rows`, optionally starting inside
    /// `remote_cwd`.
    ///
    /// A fresh channel every call - unlike [`Self::sftp`], a shell is not
    /// cached/reused across calls; the caller (the embedded terminal
    /// registry) is what tracks one persistent channel per location.
    ///
    /// SSH's `exec` request takes a single opaque command string rather than
    /// a `cwd` field, so `remote_cwd` is implemented as `cd <dir> && exec
    /// $SHELL -l`, with `dir` quoted by [`shell_quote`] so an awkward or
    /// attacker-influenced path cannot break out of the command. Without a
    /// `remote_cwd`, a plain `RequestShell` starts the account's configured
    /// login shell in its default directory.
    pub async fn open_shell(
        &self,
        term: &str,
        cols: u32,
        rows: u32,
        remote_cwd: Option<&str>,
    ) -> Result<RemoteShellChannel, SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        channel
            .request_pty(true, term, cols, rows, 0, 0, &[])
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        match remote_cwd {
            Some(cwd) => {
                let command = format!(
                    "cd {} 2>/dev/null; exec \"${{SHELL:-/bin/sh}}\" -l",
                    shell_quote(cwd)
                );
                channel
                    .exec(true, command.into_bytes())
                    .await
                    .map_err(|error| SshError::Session(error.to_string()))?;
            }
            None => {
                channel
                    .request_shell(true)
                    .await
                    .map_err(|error| SshError::Session(error.to_string()))?;
            }
        }
        let (read, write) = channel.split();
        Ok(RemoteShellChannel::new(read, write))
    }
}

struct EstablishedTransport {
    handle: client::Handle<ClientHandler>,
    /// Always [`HostKeyVerification::Trusted`] - `establish_transport` never
    /// returns `Ok` otherwise.
    verification: HostKeyVerification,
}

/// Connects and verifies the host key, stopping short of authentication.
///
/// Shared by [`SshSession::connect`] (which authenticates immediately after)
/// and [`SshSession::probe_host_key`] (which disconnects immediately after).
/// Only ever returns `Ok` when the key was trusted; an unverified or changed
/// key surfaces as the matching [`SshError`] variant, never a bare
/// `HostKeyVerification` the caller could accidentally treat as success.
async fn establish_transport(
    target: &SshConnectTarget,
    keepalive: Option<Duration>,
    known_hosts: Arc<dyn KnownHostsStore>,
    known_hosts_key: &str,
    via: Option<&SshSession>,
) -> Result<EstablishedTransport, SshError> {
    let outcome: Arc<StdMutex<Option<HostKeyVerification>>> = Arc::new(StdMutex::new(None));
    let handler = ClientHandler {
        known_hosts,
        known_hosts_key: known_hosts_key.to_owned(),
        outcome: outcome.clone(),
    };
    let config = Arc::new(client::Config {
        keepalive_interval: keepalive,
        // The default window (2 MiB) caps a transfer at one window per round trip, whatever
        // the SFTP layer keeps in flight: 66 MiB/s at 30 ms. OpenSSH's own client asks for the
        // same default, so this is where Procyon was slower (task 0504).
        window_size: CHANNEL_WINDOW,
        ..Default::default()
    });
    let address = (target.host.as_str(), target.port);

    let connecting = async {
        match via {
            // Through a jump host: a `direct-tcpip` channel of the outer session carries this
            // session's whole SSH conversation.
            Some(outer) => {
                let channel = outer
                    .handle
                    .channel_open_direct_tcpip(
                        target.host.clone(),
                        u32::from(target.port),
                        "127.0.0.1",
                        0,
                    )
                    .await?;
                client::connect_stream(config, channel.into_stream(), handler).await
            }
            None => client::connect(config, address, handler).await,
        }
    };
    let connect_result = tokio::time::timeout(CONNECT_TIMEOUT, connecting).await;
    match connect_result {
        Err(_) => Err(SshError::Timeout {
            host: target.host.clone(),
            port: target.port,
        }),
        Ok(Err(error)) => Err(host_key_or_connect_error(
            &outcome,
            &target.host,
            target.port,
            &error,
        )),
        Ok(Ok(handle)) => {
            let verification = outcome
                .lock()
                .expect("host-key outcome lock poisoned")
                .take()
                .unwrap_or(HostKeyVerification::Unverified {
                    fingerprint: String::new(),
                });
            Ok(EstablishedTransport {
                handle,
                verification,
            })
        }
    }
}

fn host_key_or_connect_error(
    outcome: &StdMutex<Option<HostKeyVerification>>,
    host: &str,
    port: u16,
    error: &russh::Error,
) -> SshError {
    match outcome
        .lock()
        .expect("host-key outcome lock poisoned")
        .take()
    {
        Some(HostKeyVerification::Unverified { fingerprint }) => {
            SshError::HostKeyUnverified { fingerprint }
        }
        Some(HostKeyVerification::Mismatch {
            fingerprint,
            expected_fingerprint,
        }) => SshError::HostKeyMismatch {
            fingerprint,
            expected_fingerprint,
        },
        _ => SshError::Connect {
            host: host.to_owned(),
            port,
            message: format!("connection rejected during transport or key exchange: {error}"),
        },
    }
}

async fn authenticate(
    handle: &mut client::Handle<ClientHandler>,
    username: &str,
    credential: &SshCredential,
) -> Result<(), SshError> {
    let result = match credential {
        SshCredential::None => handle
            .authenticate_none(username)
            .await
            .map_err(|error| SshError::Session(error.to_string()))?,
        SshCredential::Password(password) => handle
            .authenticate_password(username, password.as_str())
            .await
            .map_err(|error| SshError::Session(error.to_string()))?,
        SshCredential::KeyboardInteractive(responder) => {
            return authenticate_keyboard_interactive(handle, username, responder.as_ref()).await;
        }
        SshCredential::PrivateKeyWithCertificate {
            key,
            passphrase,
            certificate,
        } => {
            let private_key = russh::keys::decode_secret_key(
                key.as_str(),
                passphrase.as_ref().map(|value| value.as_str()),
            )
            .map_err(|error| SshError::InvalidPrivateKey(error.to_string()))?;
            let certificate = russh::keys::Certificate::from_openssh(certificate.trim())
                .map_err(|error| SshError::InvalidPrivateKey(format!("certificate: {error}")))?;
            handle
                .authenticate_openssh_cert(username, Arc::new(private_key), certificate)
                .await
                .map_err(|error| SshError::Session(error.to_string()))?
        }
        SshCredential::PrivateKey { key, passphrase } => {
            let private_key = russh::keys::decode_secret_key(
                key.as_str(),
                passphrase.as_ref().map(|value| value.as_str()),
            )
            .map_err(|error| SshError::InvalidPrivateKey(error.to_string()))?;
            // OpenSSH uses rsa-sha2-* signatures for RSA keys by default on
            // modern servers. Keep parity by preferring SHA-2 here instead of
            // leaving hash selection implicit.
            let key_with_hash = PrivateKeyWithHashAlg::new(
                Arc::new(private_key),
                Some(russh::keys::HashAlg::Sha512),
            );
            handle
                .authenticate_publickey(username, key_with_hash)
                .await
                .map_err(|error| SshError::Session(error.to_string()))?
        }
        #[cfg(unix)]
        SshCredential::Agent => {
            let auth_sock = std::env::var("SSH_AUTH_SOCK").unwrap_or_else(|_| "<unset>".to_owned());
            tracing::info!(ssh_auth_sock = %auth_sock, "connecting to the local SSH agent");
            let mut agent = AgentClient::connect_env().await.map_err(|error| {
                tracing::warn!(ssh_auth_sock = %auth_sock, %error, "could not reach the local SSH agent");
                SshError::Agent(format!(
                    "could not reach the local SSH agent (is SSH_AUTH_SOCK set and ssh-add run?): {error}"
                ))
            })?;
            return authenticate_with_agent(handle, username, &mut agent).await;
        }
        #[cfg(not(unix))]
        SshCredential::Agent => {
            return Err(SshError::Agent(
                "SSH agent authentication is not yet supported on this platform".into(),
            ));
        }
    };

    if matches!(result, AuthResult::Success) {
        Ok(())
    } else {
        Err(SshError::AuthenticationFailed)
    }
}

/// Answers the server's keyboard-interactive rounds until it accepts, refuses, or the person
/// cancels. A server that keeps asking is cut off after [`MAX_KEYBOARD_ROUNDS`].
async fn authenticate_keyboard_interactive(
    handle: &mut client::Handle<ClientHandler>,
    username: &str,
    responder: &dyn crate::types::KeyboardInteractiveResponder,
) -> Result<(), SshError> {
    use russh::client::KeyboardInteractiveAuthResponse as Response;

    let session_error = |error: russh::Error| SshError::Session(error.to_string());
    let mut response = handle
        .authenticate_keyboard_interactive_start(username, None)
        .await
        .map_err(session_error)?;
    for _ in 0..MAX_KEYBOARD_ROUNDS {
        match response {
            Response::Success => return Ok(()),
            Response::Failure { .. } => return Err(SshError::AuthenticationFailed),
            Response::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                let challenge = crate::types::KeyboardInteractiveChallenge {
                    name,
                    instructions,
                    prompts: prompts
                        .into_iter()
                        .map(|prompt| crate::types::KeyboardInteractivePrompt {
                            text: prompt.prompt,
                            echo: prompt.echo,
                        })
                        .collect(),
                };
                let Some(answers) = responder.respond(&challenge).await else {
                    return Err(SshError::Cancelled);
                };
                if answers.len() != challenge.prompts.len() {
                    return Err(SshError::Session(
                        "keyboard-interactive answers do not match the prompts".to_owned(),
                    ));
                }
                response = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(session_error)?;
            }
        }
    }
    Err(SshError::AuthenticationFailed)
}

/// Most question rounds a server may ask in one login.
const MAX_KEYBOARD_ROUNDS: usize = 8;

/// Tries every plain public-key identity the connected agent offers, in the
/// order the agent returns them, until one authenticates - matching how
/// OpenSSH's own client tries agent identities. Agent-held certificates are
/// skipped (a documented gap, not silently ignored: OpenSSH certificate
/// identities are rarer than plain keys and need a distinct
/// `authenticate_certificate_with` call this crate does not yet make).
///
/// Generic over the transport so tests can exercise this against an
/// in-process agent server via [`AgentClient::connect_uds`] rather than the
/// real environment's `SSH_AUTH_SOCK`.
#[cfg(unix)]
async fn authenticate_with_agent<S: AgentStream + Send + Unpin>(
    handle: &mut client::Handle<ClientHandler>,
    username: &str,
    agent: &mut AgentClient<S>,
) -> Result<(), SshError> {
    let identities = agent
        .request_identities()
        .await
        .map_err(|error| SshError::Agent(format!("could not list agent identities: {error}")))?;
    tracing::info!(
        identity_count = identities.len(),
        identities = ?identities
            .iter()
            .map(|identity| match identity {
                AgentIdentity::PublicKey { key, comment } => {
                    format!("{} {} ({comment})", key.algorithm(), fingerprint_of(key))
                }
                AgentIdentity::Certificate { certificate, comment } => {
                    format!(
                        "certificate {} ({comment})",
                        certificate.public_key().fingerprint(russh::keys::HashAlg::Sha256)
                    )
                }
            })
            .collect::<Vec<_>>(),
        "SSH agent reported identities",
    );
    let public_keys: Vec<PublicKey> = identities
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            AgentIdentity::Certificate { .. } => None,
        })
        .collect();
    if public_keys.is_empty() {
        return Err(SshError::Agent(
            "the SSH agent has no usable public-key identities (try `ssh-add -l`)".to_owned(),
        ));
    }

    for key in &public_keys {
        let fingerprint = fingerprint_of(key);
        let result = handle
            .authenticate_publickey_with(username, key.clone(), None, agent)
            .await
            .map_err(|error| SshError::Session(error.to_string()))?;
        tracing::info!(%fingerprint, success = matches!(result, AuthResult::Success), "tried agent identity");
        if matches!(result, AuthResult::Success) {
            return Ok(());
        }
    }
    Err(SshError::AuthenticationFailed)
}

struct ClientHandler {
    known_hosts: Arc<dyn KnownHostsStore>,
    known_hosts_key: String,
    outcome: Arc<StdMutex<Option<HostKeyVerification>>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fingerprint = fingerprint_of(&server_public_key.public_key());
        // Host certificates are not trusted by key fingerprint alone: refuse them as
        // "unverified". A known-hosts store failure must never be treated as trust either:
        // fail closed as "unverified" rather than silently accepting.
        let verification = if server_public_key.certificate().is_some() {
            HostKeyVerification::Unverified {
                fingerprint: fingerprint.clone(),
            }
        } else {
            verify_host_key(
                self.known_hosts.as_ref(),
                &self.known_hosts_key,
                &fingerprint,
            )
            .await
            .unwrap_or(HostKeyVerification::Unverified {
                fingerprint: fingerprint.clone(),
            })
        };
        let trusted = matches!(verification, HostKeyVerification::Trusted { .. });
        *self.outcome.lock().expect("host-key outcome lock poisoned") = Some(verification);
        Ok(trusted)
    }
}

#[cfg(test)]
mod tests {
    //! Exercises real `ssh-agent` wire-protocol authentication (spec §6.3)
    //! against an in-process agent server, matching this crate's fixture
    //! philosophy (`fixture.rs`'s doc comment): no external `ssh-agent`
    //! process, works identically in a sandboxed CI environment.

    use std::sync::Arc;

    #[cfg(unix)]
    use russh::keys::agent::client::AgentClient;
    #[cfg(unix)]
    use russh::keys::agent::server;
    #[cfg(unix)]
    use tokio::net::{UnixListener, UnixStream};
    use zeroize::Zeroizing;

    use super::*;
    use crate::fixture::{FIXTURE_PASSWORD, FIXTURE_USERNAME, SshFixture};
    use crate::known_hosts::InMemoryKnownHostsStore;
    use crate::shell::RemoteShellEvent;
    use crate::types::SshHostKeyPolicy;

    /// Starts an in-process agent server on an ephemeral Unix socket,
    /// pre-loaded with `identity`, and returns a client already connected to
    /// it. The server task is leaked for the test's lifetime (process exit
    /// cleans up the socket file along with the temp directory).
    #[cfg(unix)]
    async fn agent_with_identity(identity: &russh::keys::PrivateKey) -> AgentClient<UnixStream> {
        let socket_dir = tempfile::tempdir().expect("creating a temp dir for the agent socket");
        let socket_path = socket_dir.path().join("agent.sock");
        let listener =
            UnixListener::bind(&socket_path).expect("binding the in-process agent socket");

        tokio::spawn(async move {
            // Keep the temp dir alive for as long as the server runs.
            let _socket_dir = socket_dir;
            let stream = Box::pin(futures::stream::unfold(listener, |listener| async move {
                let accepted = listener.accept().await.map(|(stream, _)| stream);
                Some((accepted, listener))
            }));
            let _ = server::serve(stream, ()).await;
        });

        // Give the spawned server a moment to start listening before the
        // first connect attempt.
        tokio::task::yield_now().await;

        let mut client = AgentClient::connect_uds(&socket_path)
            .await
            .expect("connecting to the in-process agent must succeed");
        client
            .add_identity(identity, &[])
            .await
            .expect("adding the test identity to the in-process agent must succeed");
        client
    }

    #[cfg(unix)]
    async fn trusted_handle(fixture: &SshFixture) -> client::Handle<ClientHandler> {
        let known_hosts = Arc::new(InMemoryKnownHostsStore::new());
        known_hosts
            .accept("conn-1", fixture.host_key_fingerprint.clone())
            .await
            .expect("seeding the trusted fingerprint must succeed");
        let target = crate::types::SshConnectTarget {
            host: fixture.addr.ip().to_string(),
            port: fixture.addr.port(),
            username: FIXTURE_USERNAME.to_owned(),
        };
        establish_transport(&target, None, known_hosts, "conn-1", None)
            .await
            .expect("establishing the transport against the trusted fixture must succeed")
            .handle
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agent_authentication_succeeds_with_the_fixture_s_authorized_key() {
        let fixture = SshFixture::start().await;
        let mut agent = agent_with_identity(&fixture.authorized_client_key).await;
        let mut handle = trusted_handle(&fixture).await;

        authenticate_with_agent(&mut handle, FIXTURE_USERNAME, &mut agent)
            .await
            .expect("the agent's authorized identity must authenticate");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agent_authentication_fails_when_the_agent_only_holds_an_unauthorized_key() {
        let fixture = SshFixture::start().await;
        let unauthorized_key =
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .expect("generating an unauthorized test key must succeed");
        let mut agent = agent_with_identity(&unauthorized_key).await;
        let mut handle = trusted_handle(&fixture).await;

        let error = authenticate_with_agent(&mut handle, FIXTURE_USERNAME, &mut agent)
            .await
            .expect_err("an identity the server never authorized must be rejected");

        assert_eq!(error, SshError::AuthenticationFailed);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agent_authentication_reports_a_typed_error_when_the_agent_has_no_identities() {
        let fixture = SshFixture::start().await;
        let socket_dir = tempfile::tempdir().expect("creating a temp dir for the agent socket");
        let socket_path = socket_dir.path().join("empty-agent.sock");
        let listener =
            UnixListener::bind(&socket_path).expect("binding the in-process agent socket");
        tokio::spawn(async move {
            let _socket_dir = socket_dir;
            let stream = Box::pin(futures::stream::unfold(listener, |listener| async move {
                let accepted = listener.accept().await.map(|(stream, _)| stream);
                Some((accepted, listener))
            }));
            let _ = server::serve(stream, ()).await;
        });
        tokio::task::yield_now().await;
        let mut agent = AgentClient::connect_uds(&socket_path)
            .await
            .expect("connecting to the empty in-process agent must succeed");
        let mut handle = trusted_handle(&fixture).await;

        let error = authenticate_with_agent(&mut handle, FIXTURE_USERNAME, &mut agent)
            .await
            .expect_err("an agent with no identities must not silently succeed");

        assert!(matches!(error, SshError::Agent(_)), "got {error:?}");
    }

    /// Connects and authenticates a full [`SshSession`] against `fixture`
    /// with password auth, for task 0105's remote-shell-channel tests below.
    async fn connected_session(fixture: &SshFixture) -> SshSession {
        let known_hosts = Arc::new(InMemoryKnownHostsStore::new());
        known_hosts
            .accept("conn-1", fixture.host_key_fingerprint.clone())
            .await
            .expect("seeding the trusted fingerprint must succeed");
        let params = SshConnectionParameters {
            target: SshConnectTarget {
                host: fixture.addr.ip().to_string(),
                port: fixture.addr.port(),
                username: FIXTURE_USERNAME.to_owned(),
            },
            credential: SshCredential::Password(Zeroizing::new(FIXTURE_PASSWORD.to_owned())),
            host_key_policy: SshHostKeyPolicy::RequireKnownHost,
            keepalive: None,
            jump: None,
        };
        SshSession::connect(&params, known_hosts, "conn-1")
            .await
            .expect("connecting to the trusted fixture must succeed")
    }

    /// The fixture echoes shell input; on an SFTP channel an echo lands among the replies, and
    /// inside one when flow control splits it, which looks like a corrupted download.
    #[tokio::test]
    async fn the_fixture_answers_an_sftp_request_without_echoing_it() {
        let fixture = SshFixture::start().await;
        let session = connected_session(&fixture).await;
        let mut channel = session
            .handle
            .channel_open_session()
            .await
            .expect("channel");
        channel
            .request_subsystem(true, "sftp")
            .await
            .expect("subsystem");
        // SSH_FXP_INIT, version 3.
        channel
            .data_bytes(vec![0, 0, 0, 5, 1, 0, 0, 0, 3])
            .await
            .expect("init");

        let first = loop {
            match channel.wait().await.expect("a reply") {
                russh::ChannelMsg::Data { data } => break data,
                _ => continue,
            }
        };
        assert_eq!(first.get(4), Some(&2), "SSH_FXP_VERSION, got {first:?}");
    }

    #[tokio::test]
    async fn open_shell_without_a_cwd_requests_a_plain_shell_and_echoes_written_data() {
        let fixture = SshFixture::start().await;
        let session = connected_session(&fixture).await;

        let channel = session
            .open_shell("xterm-256color", 80, 24, None)
            .await
            .expect("opening a shell channel must succeed");
        let mut reader = channel.reader;
        let writer = channel.writer;

        writer.write(b"hello").await.expect("writing must succeed");
        let event = reader
            .next()
            .await
            .expect("an echoed event must arrive before the channel closes");
        assert_eq!(event, RemoteShellEvent::Data(b"hello".to_vec()));

        assert!(
            fixture
                .last_exec_command
                .lock()
                .expect("fixture exec-command lock poisoned")
                .is_none(),
            "a plain shell request must never go through exec"
        );
    }

    #[tokio::test]
    async fn closing_a_shell_reaches_the_server() {
        let fixture = SshFixture::start().await;
        let session = connected_session(&fixture).await;
        let channel = session
            .open_shell("xterm-256color", 80, 24, None)
            .await
            .expect("opening a shell channel must succeed");

        channel.writer.close().await.expect("closing must succeed");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while fixture
            .closed_channels
            .load(std::sync::atomic::Ordering::SeqCst)
            == 0
        {
            assert!(std::time::Instant::now() < deadline, "no close arrived");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn open_shell_with_a_cwd_execs_a_quoted_cd_prefixed_login_shell() {
        let fixture = SshFixture::start().await;
        let session = connected_session(&fixture).await;

        let channel = session
            .open_shell("xterm-256color", 80, 24, Some("/tmp/o'brien"))
            .await
            .expect("opening a shell channel with a cwd must succeed");
        // The client-side `.exec(...).await` only waits for the request to be
        // enqueued for sending, not for the server to have processed it (see
        // `ChannelWriteHalf::send_msg`). Round-tripping one write/echo first
        // forces a wait for a response that can only arrive after the
        // server's single-threaded, in-order request processing already
        // recorded the exec command.
        let mut reader = channel.reader;
        channel
            .writer
            .write(b"ping")
            .await
            .expect("writing must succeed");
        reader
            .next()
            .await
            .expect("an echoed event must arrive before the channel closes");

        let recorded = fixture
            .last_exec_command
            .lock()
            .expect("fixture exec-command lock poisoned")
            .clone()
            .expect("an exec command must have been recorded");
        let command = String::from_utf8(recorded).expect("exec command must be valid UTF-8");

        assert_eq!(
            command, "cd '/tmp/o'\\''brien' 2>/dev/null; exec \"${SHELL:-/bin/sh}\" -l",
            "the awkward path must be safely single-quoted, not interpolated raw"
        );
    }

    #[tokio::test]
    async fn resize_sends_a_window_change_request_without_error() {
        let fixture = SshFixture::start().await;
        let session = connected_session(&fixture).await;
        let channel = session
            .open_shell("xterm-256color", 80, 24, None)
            .await
            .expect("opening a shell channel must succeed");

        channel
            .writer
            .resize(100, 40)
            .await
            .expect("resizing an open shell channel must succeed");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn exec_collects_output_and_the_exit_status_and_honours_limits() {
        use crate::exec::ExecLimits;
        use tokio_util::sync::CancellationToken;

        let fixture = crate::fixture::SshFixture::start().await;
        fixture.run_commands();
        let session = connected_session(&fixture).await;

        let output = session
            .exec(
                "printf 'out'; printf 'err' >&2; exit 3",
                ExecLimits::default(),
                &CancellationToken::new(),
            )
            .await
            .expect("command runs");
        assert_eq!(output.stdout, b"out");
        assert_eq!(output.stderr, b"err");
        assert_eq!(output.exit_status, Some(3));

        let too_big = session
            .exec(
                "head -c 100000 /dev/zero",
                ExecLimits {
                    max_output_bytes: 1000,
                    ..ExecLimits::default()
                },
                &CancellationToken::new(),
            )
            .await;
        assert!(too_big.is_err());

        let slow = session
            .exec(
                "sleep 5",
                ExecLimits {
                    timeout: std::time::Duration::from_millis(100),
                    ..ExecLimits::default()
                },
                &CancellationToken::new(),
            )
            .await;
        assert!(slow.is_err(), "a slow command times out");

        let token = CancellationToken::new();
        token.cancel();
        assert!(
            session
                .exec("sleep 5", ExecLimits::default(), &token)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_server_that_refuses_commands_makes_exec_fail() {
        use crate::exec::ExecLimits;
        use tokio_util::sync::CancellationToken;

        let fixture = crate::fixture::SshFixture::start().await;
        fixture.refuse_commands();
        let session = connected_session(&fixture).await;
        assert!(
            session
                .exec("true", ExecLimits::default(), &CancellationToken::new())
                .await
                .is_err()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn copy_data_copies_inside_the_server_and_reports_when_it_is_missing() {
        let fixture = crate::fixture::SshFixture::start().await;
        std::fs::write(fixture.path("a.bin"), vec![7_u8; 100_000]).expect("write");
        let session = connected_session(&fixture).await;
        assert!(
            session
                .sftp_copy_data("/a.bin", "/b.bin")
                .await
                .expect("copy-data")
        );
        assert_eq!(
            std::fs::read(fixture.path("b.bin")).expect("copy"),
            vec![7_u8; 100_000]
        );

        let old = crate::fixture::SshFixture::start().await;
        old.withhold_copy_data();
        std::fs::write(old.path("a.bin"), b"x").expect("write");
        let session = connected_session(&old).await;
        assert!(
            !session
                .sftp_copy_data("/a.bin", "/b.bin")
                .await
                .expect("answer")
        );
        assert!(!old.path("b.bin").exists());
    }
}
