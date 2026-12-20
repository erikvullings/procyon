//! Connection-agnostic SSH types (task 0104).
//!
//! This crate never depends on `fm-connections`: the workspace's layering
//! fitness test (`fm-test-support`) requires strictly-downward dependencies,
//! and `fm-connections` already sits above `fm-vfs`/`fm-credentials` in that
//! ordering, so a real dependency here would push `fm-ssh`, and transitively
//! `fm-vfs-sftp`, above `fm-application` - which then could no longer
//! register the provider or wire the dialer. Instead this module defines its
//! own minimal, connection-agnostic types (mirroring how `fm_events::ConnectionStatusPayload`
//! deliberately duplicates `fm_connections::ConnectionStatus` for the same
//! reason); `fm-application` is the one layer allowed to depend on both
//! crates and is where the translation between them happens.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use zeroize::Zeroizing;

/// Where to connect and as whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshConnectTarget {
    /// Hostname or IP address.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Remote username.
    pub username: String,
}

/// How to authenticate an SSH session.
///
/// Mirrors `fm_connections::SshAuthenticationMethod`'s resolved secret shape,
/// not the method enum itself: by the time a caller builds this, the
/// credential has already been resolved from a `CredentialStore`.
#[derive(Clone)]
pub enum SshCredential {
    /// No credential is presented (for example a server configured to allow
    /// anonymous or host-based auth); rarely useful, kept for completeness.
    None,
    /// Password authentication.
    Password(Zeroizing<String>),
    /// Private-key authentication. `key` is PEM (OpenSSH-format) text, not a
    /// file path - credentials are held in memory only.
    PrivateKey {
        /// PEM/OpenSSH-format private key text.
        key: Zeroizing<String>,
        /// Passphrase protecting `key`, if any.
        passphrase: Option<Zeroizing<String>>,
    },
    /// Delegates to a running SSH agent.
    ///
    /// Not implemented in this task (spec/task notes: "start with
    /// password/private-key auth; agent... can follow") - using this variant
    /// reports [`crate::SshError::UnsupportedAuthenticationMethod`].
    Agent,
    /// Private-key authentication with an OpenSSH user certificate (`<key>-cert.pub`): the
    /// server trusts the CA that signed it instead of listing the key (task 0505).
    PrivateKeyWithCertificate {
        /// PEM/OpenSSH-format private key text.
        key: Zeroizing<String>,
        /// Passphrase protecting `key`, if any.
        passphrase: Option<Zeroizing<String>>,
        /// The certificate in OpenSSH text form (`ssh-ed25519-cert-v01@openssh.com AAAA...`).
        certificate: String,
    },
    /// Keyboard-interactive: the server sends prompts (password, one-time code, ...) in one or
    /// more rounds and the responder answers them (task 0505).
    KeyboardInteractive(Arc<dyn KeyboardInteractiveResponder>),
}

/// One question of a keyboard-interactive round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardInteractivePrompt {
    /// The text to show, for example `Verification code: `.
    pub text: String,
    /// Whether what is typed may be shown (`false` for secrets).
    pub echo: bool,
}

/// One round of server questions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardInteractiveChallenge {
    /// Title the server gave the round (often empty).
    pub name: String,
    /// Instructions the server gave (often empty).
    pub instructions: String,
    /// The questions, in order. May be empty: the server then only wants an acknowledgement.
    pub prompts: Vec<KeyboardInteractivePrompt>,
}

/// Answers keyboard-interactive rounds, typically by asking the person.
///
/// Answers are used for this login only and never stored by this crate.
#[async_trait]
pub trait KeyboardInteractiveResponder: Send + Sync {
    /// One answer per prompt, in order, or `None` when the person cancelled (the login then
    /// fails with [`crate::SshError::Cancelled`]).
    async fn respond(&self, challenge: &KeyboardInteractiveChallenge) -> Option<Vec<String>>;
}

/// How this session treats the remote host key, mirroring
/// `fm_connections::HostKeyPolicy` (kept as a separate type for the same
/// layering reason documented on this module).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshHostKeyPolicy {
    /// Prompt for explicit confirmation the first time a host key is seen,
    /// then persist it; a later mismatch is always rejected.
    PromptOnFirstUse,
    /// Only ever succeed if the host key was already explicitly accepted and
    /// stored; never auto-accept, even on the first connection.
    RequireKnownHost,
}

/// Full parameters for one SSH connection attempt.
#[derive(Clone)]
pub struct SshConnectionParameters {
    /// Where to connect and as whom.
    pub target: SshConnectTarget,
    /// How to authenticate.
    pub credential: SshCredential,
    /// How to treat the remote host key.
    pub host_key_policy: SshHostKeyPolicy,
    /// Keepalive interval, if any.
    pub keepalive: Option<Duration>,
    /// A host to reach this one through (`ProxyJump`), with its own parameters: this session
    /// runs over a `direct-tcpip` channel of that one. Chains nest; depth is limited to
    /// [`MAX_JUMP_DEPTH`].
    pub jump: Option<Box<SshJump>>,
}

/// Most hops a chain of jump hosts may have.
pub const MAX_JUMP_DEPTH: usize = 4;

/// A hop in front of a connection.
#[derive(Clone)]
pub struct SshJump {
    /// Key this hop's host key is verified under in the known-hosts store, so every hop is
    /// checked against its own saved fingerprint.
    pub known_hosts_key: String,
    /// How to reach and log in to the hop.
    pub parameters: SshConnectionParameters,
}
