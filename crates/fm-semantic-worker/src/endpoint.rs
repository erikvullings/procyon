use super::*;

/// Failure to construct an owner-only Windows named-pipe policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PipeSecurityError {
    /// The supplied current-user SID was not a canonical numeric SID.
    #[error("invalid current-user security identifier")]
    InvalidUserSid,
}

/// Builds a protected Windows security descriptor granting access only to the
/// supplied current-user SID.
///
/// # Errors
///
/// Returns [`PipeSecurityError::InvalidUserSid`] rather than allowing SDDL
/// syntax to be injected through an invalid SID.
pub fn owner_only_pipe_sddl(user_sid: &str) -> Result<String, PipeSecurityError> {
    let Some(components) = user_sid.strip_prefix("S-") else {
        return Err(PipeSecurityError::InvalidUserSid);
    };
    let mut components = components.split('-');
    if components.clone().count() < 2
        || components.any(|component| {
            component.is_empty() || !component.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return Err(PipeSecurityError::InvalidUserSid);
    }
    Ok(format!("O:{user_sid}G:{user_sid}D:P(A;;GA;;;{user_sid})"))
}

/// Reports whether a Windows named-pipe path is explicitly local.
#[must_use]
pub fn is_local_named_pipe_endpoint(name: &str) -> bool {
    const LOCAL_PIPE_PREFIX: &str = r"\\.\pipe\";
    name.get(..LOCAL_PIPE_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(LOCAL_PIPE_PREFIX))
        && name.len() > LOCAL_PIPE_PREFIX.len()
}

/// The platform-local endpoint used by a worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// A Unix-domain socket path.
    #[cfg(unix)]
    Unix(PathBuf),
    /// A Windows named-pipe name.
    #[cfg(windows)]
    Windows(String),
}

impl Endpoint {
    /// Selects the platform endpoint inside a per-user runtime directory.
    #[must_use]
    pub fn for_runtime_directory(directory: &Path) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;

            const SAFE_SOCKET_PATH_BYTES: usize = 96;
            let local = directory.join("semantic-worker.sock");
            if local.as_os_str().as_bytes().len() <= SAFE_SOCKET_PATH_BYTES {
                return Self::Unix(local);
            }

            let key = directory
                .as_os_str()
                .as_bytes()
                .iter()
                .fold(14695981039346656037_u64, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(1099511628211)
                });
            let uid = rustix::process::geteuid().as_raw();
            Self::Unix(
                Path::new("/tmp")
                    .join(format!("procyon-semantic-{uid}-{key:016x}"))
                    .join("worker.sock"),
            )
        }
        #[cfg(windows)]
        {
            let key = directory
                .to_string_lossy()
                .bytes()
                .fold(0_u64, |hash, byte| {
                    hash.wrapping_mul(1099511628211) ^ u64::from(byte)
                });
            Self::Windows(format!(r"\\.\pipe\procyon-semantic-{key:016x}"))
        }
    }

    /// Reports whether the endpoint currently exists.
    #[must_use]
    pub fn exists(&self) -> bool {
        match self {
            #[cfg(unix)]
            Self::Unix(path) => path.exists(),
            #[cfg(windows)]
            Self::Windows(_) => false,
        }
    }
}

/// A cryptographically random launch-time authentication secret.
#[derive(Clone, PartialEq, Eq)]
pub struct LaunchSecret([u8; 32]);

impl LaunchSecret {
    /// Generates a new ephemeral secret.
    #[must_use]
    pub fn generate() -> Self {
        Self(rand::random())
    }

    /// Constructs a provisioned secret from exactly 32 bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes needed to provision the other endpoint.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for LaunchSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("LaunchSecret([REDACTED])")
    }
}

/// Runtime policy for one worker.
#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub(crate) endpoint: Endpoint,
    pub(crate) secret: LaunchSecret,
    pub(crate) versions: VersionRange,
    pub(crate) limits: ProtocolLimits,
    pub(crate) idle_timeout: Duration,
    pub(crate) session_lifetime: Option<Duration>,
    pub(crate) ingestion_timeout: Option<Duration>,
    pub(crate) atomic_ingestion_delay: Duration,
    pub(crate) test_query_scan_delay: Duration,
    pub(crate) test_query_write_delay: Duration,
    pub(crate) test_event_scan_delay: Duration,
    pub(crate) test_event_phase_bytes: usize,
    pub(crate) test_idle_wait_delay: Duration,
    #[cfg(feature = "experimental-large-pdf")]
    pub(crate) pdf_child_executable: Option<PathBuf>,
}

impl WorkerConfig {
    /// Creates a worker configuration with bounded defaults.
    #[must_use]
    pub fn new(endpoint: Endpoint, secret: LaunchSecret) -> Self {
        Self {
            endpoint,
            secret,
            versions: VersionRange::exact(ProtocolVersion::new(1)),
            limits: ProtocolLimits::default(),
            idle_timeout: Duration::from_secs(30),
            session_lifetime: None,
            ingestion_timeout: None,
            atomic_ingestion_delay: Duration::ZERO,
            test_query_scan_delay: Duration::ZERO,
            test_query_write_delay: Duration::ZERO,
            test_event_scan_delay: Duration::ZERO,
            test_event_phase_bytes: 0,
            test_idle_wait_delay: Duration::ZERO,
            #[cfg(feature = "experimental-large-pdf")]
            pdf_child_executable: None,
        }
    }

    /// Overrides the protocol versions served by this worker.
    #[must_use]
    pub fn with_versions(mut self, versions: VersionRange) -> Self {
        self.versions = versions;
        self
    }

    /// Overrides the idle timeout used after the last client disconnects.
    #[must_use]
    pub fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// Overrides the lifetime of newly authenticated sessions.
    #[must_use]
    pub fn with_session_lifetime(mut self, lifetime: Duration) -> Self {
        self.session_lifetime = Some(lifetime);
        self
    }

    /// Overrides the maximum time allowed between ingestion start and its
    /// final content chunk.
    #[must_use]
    pub fn with_ingestion_timeout(mut self, timeout: Duration) -> Self {
        self.ingestion_timeout = Some(
            timeout.min(
                self.limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Stream),
            ),
        );
        self
    }

    /// Overrides protocol resource limits.
    #[must_use]
    pub fn with_limits(mut self, limits: ProtocolLimits) -> Self {
        self.limits = limits;
        self.ingestion_timeout = self.ingestion_timeout.map(|timeout| {
            timeout.min(
                self.limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Stream),
            )
        });
        self
    }

    /// Returns the configured ingestion timeout after applying the stream
    /// deadline ceiling.
    #[must_use]
    pub fn effective_ingestion_timeout(&self) -> Duration {
        self.ingestion_timeout.unwrap_or_else(|| {
            self.limits
                .deadline(fm_semantic_protocol::DeadlineKind::Stream)
        })
    }

    /// Adds a deterministic delay to the fake engine's atomic commit.
    #[must_use]
    pub fn with_atomic_ingestion_delay(mut self, delay: Duration) -> Self {
        self.atomic_ingestion_delay = delay;
        self
    }

    /// Adds deterministic fake-engine work to each scanned document. This is
    /// intended for query scheduling and cancellation tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_test_query_scan_delay(mut self, delay: Duration) -> Self {
        self.test_query_scan_delay = delay;
        self
    }

    /// Adds a deterministic delay while the fake engine writes each query
    /// result. This is intended for transport deadline tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_test_query_write_delay(mut self, delay: Duration) -> Self {
        self.test_query_write_delay = delay;
        self
    }

    /// Adds deterministic fake-engine work to each prepared event. This is
    /// intended for event scheduling and deadline tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_test_event_scan_delay(mut self, delay: Duration) -> Self {
        self.test_event_scan_delay = delay;
        self
    }

    /// Overrides the fake event phase size for response-limit tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_test_event_phase_bytes(mut self, bytes: usize) -> Self {
        self.test_event_phase_bytes = bytes;
        self
    }

    /// Widens idle-state transitions for deterministic lifecycle race tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_test_idle_wait_delay(mut self, delay: Duration) -> Self {
        self.test_idle_wait_delay = delay;
        self
    }

    /// Overrides the same-executable child path for isolated integration tests.
    #[cfg(feature = "experimental-large-pdf")]
    #[must_use]
    pub fn with_pdf_child_executable(mut self, executable: PathBuf) -> Self {
        self.pdf_child_executable = Some(executable);
        self
    }
}

/// Worker-server startup or transport failure.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// Local IPC failed.
    #[error("worker local IPC failed: {0}")]
    Io(#[from] io::Error),
    /// Framing failed.
    #[error(transparent)]
    Frame(#[from] FrameError),
    /// Runtime directory ownership or permissions are unsafe.
    #[error("unsafe worker runtime directory: {0}")]
    UnsafeRuntimeDirectory(String),
    /// Another worker already owns the per-user lifetime lock.
    #[error("another semantic worker is already running")]
    AlreadyRunning,
}

/// Typed host-side worker failure.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// Local IPC failed.
    #[error("worker local IPC failed: {0}")]
    Io(#[from] io::Error),
    /// Framing failed.
    #[error(transparent)]
    Frame(#[from] FrameError),
    /// Authentication was rejected without exposing either secret.
    #[error("worker authentication was rejected")]
    Unauthenticated,
    /// Protocol negotiation requires a component update.
    #[error("worker protocol is incompatible: {code:?}: {message}")]
    Incompatible {
        /// Stable compatibility category.
        code: v1::ErrorCode,
        /// Actionable diagnostic.
        message: String,
    },
    /// A typed remote operation failure.
    #[error("worker request failed: {code:?}: {message}")]
    Remote {
        /// Stable protocol category.
        code: v1::ErrorCode,
        /// Actionable diagnostic.
        message: String,
    },
    /// The worker disconnected before completing the request.
    #[error("worker disconnected before completing the request")]
    Disconnected,
    /// The worker returned an unexpected response shape.
    #[error("worker returned an unexpected response")]
    UnexpectedResponse,
    /// Other clients are still using the shared worker.
    #[error("worker shutdown requires {remaining_clients} other connected client(s) to disconnect")]
    ShutdownBlocked {
        /// Number of other connections that must close before retrying.
        remaining_clients: u32,
    },
    /// The connected worker did not negotiate an optional capability.
    #[error("worker does not support the {capability:?} capability")]
    CapabilityUnavailable {
        /// Capability the caller required.
        capability: v1::Capability,
    },
    /// The local endpoint is not protected for the current user.
    #[error("worker endpoint is not protected for the current user")]
    InsecureEndpoint,
    /// The worker advertised invalid or unsafe resource limits.
    #[error("worker advertised invalid resource limits: {0}")]
    InvalidNegotiatedLimits(#[from] NegotiatedLimitsError),
    /// The worker selected a protocol version outside the caller's range.
    #[error("worker selected a protocol version outside the requested range")]
    InvalidNegotiatedVersion,
    /// The configured secret file was malformed or unsafe.
    #[error("invalid worker secret file")]
    InvalidSecretFile,
    /// The host selected a developer model whose installed artifact is unusable.
    #[error("active developer model pack is invalid: {0}")]
    InvalidDeveloperModelPack(String),
    /// The host's verified managed component selection is incomplete or stale.
    #[error("managed semantic components are unavailable: {0}")]
    InvalidManagedComponents(String),
    /// A worker acknowledged shutdown but did not release its endpoint in time.
    #[error("semantic worker did not stop within the shutdown deadline")]
    ShutdownTimedOut,
}
