//! Local IPC client, launcher, and isolated semantic worker runtime.
//!
//! Only opaque identifiers, metadata, and caller-provided bytes cross this
//! boundary. The worker has no file-provider or network-facing dependency.

pub mod advanced;
mod corpus_projection;
pub mod corpus_theme_ipc;
pub mod corpus_theme_storage;
pub mod corpus_themes;
#[cfg(feature = "semantic-runtime")]
pub mod developer_bundle;
#[cfg(feature = "semantic-runtime")]
mod developer_onnx;
pub mod document_summary;
pub mod embedding;
pub mod face_models;
#[cfg(feature = "faces-onnx")]
pub mod face_onnx;
#[cfg(feature = "faces")]
pub mod face_pipeline;
#[cfg(feature = "faces")]
pub mod face_vectors;
#[cfg(feature = "gemma-probe")]
pub mod gemma_audio;
#[cfg(feature = "gemma-probe")]
pub mod gemma_audio_decode;
#[cfg(feature = "gemma-probe")]
pub mod gemma_audio_features;
#[cfg(feature = "gemma-probe")]
mod gemma_compute;
#[cfg(feature = "gemma-probe")]
pub mod gemma_embedding;
#[cfg(feature = "gemma-probe")]
pub mod gemma_fusion;
#[cfg(feature = "gemma-launch")]
pub mod gemma_launch;
#[cfg(feature = "gemma-probe")]
pub mod gemma_multimodal;
#[cfg(feature = "gemma-probe")]
pub mod gemma_native;
#[cfg(feature = "gemma-probe")]
pub mod gemma_probe;
#[cfg(feature = "gemma-probe")]
pub mod gemma_vision;
#[cfg(feature = "gemma-probe")]
pub mod gemma_visual;
pub mod ingestion;
mod kmeans;
pub mod knowledge_ipc;
pub mod knowledge_retrieval;
#[cfg(any(feature = "faces-onnx", feature = "semantic-runtime"))]
mod onnx_environment;
#[cfg(feature = "experimental-pdf-render")]
mod pdf_render_child;
#[cfg(feature = "experimental-large-pdf")]
pub mod pdf_text_child;
pub mod photo_clusters;
pub mod photo_ipc;
#[cfg(feature = "zvec")]
pub mod photo_vectors;
pub mod rag_retrieval;
pub mod representative_selection;
pub mod semantic_search;
pub mod semantic_storage;
pub mod vocabulary_analysis;
pub mod vocabulary_labelling;
pub mod vocabulary_themes;
#[cfg(feature = "zvec")]
pub mod zvec_storage;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fm_semantic_protocol::{
    DeadlineKind, FrameError, LimitError, NegotiatedLimitsError, NegotiationError, Negotiator,
    ProtocolLimits, ProtocolVersion, RequestValidationError, SessionToken, StreamBudget,
    VersionRange, read_frame, v1, validate_ingestion_with_limits, validate_knowledge_search,
    validate_query, write_frame,
};
use prost::Message;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex as AsyncMutex, Notify, OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio_util::sync::CancellationToken;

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
    endpoint: Endpoint,
    secret: LaunchSecret,
    versions: VersionRange,
    limits: ProtocolLimits,
    idle_timeout: Duration,
    session_lifetime: Option<Duration>,
    ingestion_timeout: Option<Duration>,
    atomic_ingestion_delay: Duration,
    test_query_scan_delay: Duration,
    test_query_write_delay: Duration,
    test_event_scan_delay: Duration,
    test_event_phase_bytes: usize,
    test_idle_wait_delay: Duration,
    #[cfg(feature = "experimental-large-pdf")]
    pdf_child_executable: Option<PathBuf>,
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

// One long-lived value per connector; boxing `Desktop` would only add indirection to every match.
#[allow(clippy::large_enum_variant)]
enum ConnectorSource {
    Provisioned(LaunchSecret),
    /// Joins a worker that another host process launched and owns, without
    /// ever starting, replacing, or stopping it.
    Attached {
        runtime_directory: PathBuf,
    },
    Desktop {
        runtime_directory: PathBuf,
        executable: PathBuf,
        idle_timeout: Duration,
        startup_timeout: Duration,
        managed_worker: Option<ManagedWorkerResolver>,
        developer_managed_worker: Option<DeveloperManagedWorkerResolver>,
        developer_data_directory: Option<PathBuf>,
        developer_native_library_directory: Option<PathBuf>,
        developer_model_pack: Option<DeveloperModelPackResolver>,
        developer_ocr_executable: Option<DeveloperOcrExecutableResolver>,
        developer_ocr_retention: Option<OcrRetentionDirectoryResolver>,
    },
}

/// Host-owned launch-time OCR resolvers for a developer-bundle worker.
#[derive(Clone)]
pub struct DeveloperOcrResolvers {
    /// Discovered executable, present only with consent.
    pub executable: DeveloperOcrExecutableResolver,
    /// Output-retention directory, present only with the replace-original opt-in.
    pub retention: OcrRetentionDirectoryResolver,
}

/// Resolves the host-private directory in which the worker retains OCR output
/// so the host can verify and apply it (task 0286). `None` disables retention.
pub type OcrRetentionDirectoryResolver = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// Resolves the host-owned path of the currently activated developer model pack.
///
/// Installation happens long after the connector is built, so the path is
/// resolved at launch time rather than captured at startup. Only the host may
/// supply this: nothing reachable from a frontend request contributes to it.
pub type DeveloperModelPackResolver =
    Arc<dyn Fn() -> Result<Option<PathBuf>, String> + Send + Sync>;

/// Resolves OCRmyPDF from host-owned consent and executable discovery at launch.
pub type DeveloperOcrExecutableResolver = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// Resolves a development-only managed model when the active profile needs
/// original files instead of a model pack.
pub type DeveloperManagedWorkerResolver =
    Arc<dyn Fn() -> Result<Option<ManagedWorkerLaunch>, String> + Send + Sync>;

/// The installed model shape selected by the trusted host for a managed worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagedModel {
    /// Existing production E5 model pack.
    Pack(PathBuf),
    /// Original pinned EmbeddingGemma 2 files with immutable library settings.
    #[cfg(feature = "gemma-launch")]
    Gemma {
        /// The five host-verified original model files.
        files: crate::gemma_launch::GemmaNativeFiles,
        /// Supported Matryoshka vector width.
        dimensions: usize,
        /// Enabled media encoders for this library.
        media: crate::gemma_launch::GemmaMedia,
    },
}

/// Host-verified paths required to launch one installed production worker generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedWorkerLaunch {
    executable: PathBuf,
    data_directory: PathBuf,
    native_library_directory: PathBuf,
    model: ManagedModel,
    ocrmypdf_executable: Option<PathBuf>,
    ocr_retention_directory: Option<PathBuf>,
    face_models: Option<face_models::InstalledFaceModelSpec>,
    #[cfg(feature = "gemma-launch")]
    development_cpu_images: bool,
    #[cfg(feature = "gemma-launch")]
    forced_cpu: bool,
}

impl ManagedWorkerLaunch {
    /// The verified model selected for this launch.
    #[must_use]
    pub const fn model(&self) -> &ManagedModel {
        &self.model
    }

    /// Records paths selected exclusively from verified managed component state.
    #[must_use]
    pub fn new(
        executable: PathBuf,
        data_directory: PathBuf,
        native_library_directory: PathBuf,
        model_pack: PathBuf,
    ) -> Self {
        Self {
            executable,
            data_directory,
            native_library_directory,
            model: ManagedModel::Pack(model_pack),
            ocrmypdf_executable: None,
            ocr_retention_directory: None,
            face_models: None,
            #[cfg(feature = "gemma-launch")]
            development_cpu_images: false,
            #[cfg(feature = "gemma-launch")]
            forced_cpu: false,
        }
    }

    /// Construct a managed launch from the five verified original Gemma files.
    #[cfg(feature = "gemma-launch")]
    #[must_use]
    pub fn new_gemma(
        executable: PathBuf,
        data_directory: PathBuf,
        native_library_directory: PathBuf,
        files: crate::gemma_launch::GemmaNativeFiles,
        dimensions: usize,
        media: crate::gemma_launch::GemmaMedia,
    ) -> Self {
        Self {
            executable,
            data_directory,
            native_library_directory,
            model: ManagedModel::Gemma {
                files,
                dimensions,
                media,
            },
            ocrmypdf_executable: None,
            ocr_retention_directory: None,
            face_models: None,
            development_cpu_images: false,
            forced_cpu: false,
        }
    }

    /// Records the host-discovered canonical OCRmyPDF executable to hand the
    /// worker as a typed fixed CLI argument.
    ///
    /// Only a trusted desktop host that has both durable OCR consent and a
    /// supported discovered installation supplies this. Nothing reachable from
    /// a frontend request contributes to it, and the value is re-validated
    /// (absolute, regular file) before it is ever passed on. `None` launches
    /// the worker without OCR remediation.
    #[must_use]
    pub fn with_ocrmypdf_executable(mut self, executable: Option<PathBuf>) -> Self {
        self.ocrmypdf_executable = sanitize_ocrmypdf_executable(executable);
        self
    }

    /// Hands the worker the installed, verified faces pack (task 0427). The worker re-verifies
    /// each file's SHA-256 and loads the ONNX models lazily on the first face request; `None`
    /// launches it without face recognition.
    #[must_use]
    pub fn with_face_models(mut self, models: Option<face_models::InstalledFaceModelSpec>) -> Self {
        self.face_models = models;
        self
    }

    /// Records the host-private directory in which the worker retains OCR
    /// output (as `<source sha256>.pdf`) for host-side verification and
    /// replacement of the original (task 0286).
    ///
    /// Supplied only while the user has opted in. The worker receives it as an
    /// environment variable it validates (absolute existing directory); it
    /// gains no authority over user files and the host does the replacing.
    #[must_use]
    pub fn with_ocr_retention_directory(mut self, directory: Option<PathBuf>) -> Self {
        self.ocr_retention_directory = sanitize_ocr_retention_directory(directory);
        self
    }

    /// Force the development Gemma worker to CPU for baseline measurements.
    #[cfg(feature = "gemma-launch")]
    #[must_use]
    pub fn with_development_cpu_images(mut self) -> Self {
        self.development_cpu_images = true;
        self
    }

    /// Force a Gemma worker onto its native CPU backend even when a GPU is available.
    ///
    /// Supported in production workers for CPU-fallback qualification; it has no
    /// effect on E5 model-pack launches.
    #[cfg(feature = "gemma-launch")]
    #[must_use]
    pub fn with_forced_cpu(mut self) -> Self {
        self.forced_cpu = true;
        self
    }

    /// Applies [`gemma_launch::GEMMA_FORCE_CPU_ENV`] from the host process environment.
    #[cfg(feature = "gemma-launch")]
    #[must_use]
    fn with_host_cpu_override(self, value: Option<&std::ffi::OsStr>) -> Self {
        if gemma_launch::gemma_cpu_forced(value) {
            self.with_forced_cpu()
        } else {
            self
        }
    }
}

/// Accepts only an absolute path to an existing regular file.
///
/// The host discovers and canonicalizes the executable, but a bad or stale
/// path must never reach the worker as a runnable command: it is dropped so
/// the worker simply launches without OCR rather than trusting an unusable or
/// relative argument.
fn sanitize_ocrmypdf_executable(executable: Option<PathBuf>) -> Option<PathBuf> {
    executable.filter(|path| path.is_absolute() && path.is_file())
}

/// Accepts only an absolute path to an existing directory.
fn sanitize_ocr_retention_directory(directory: Option<PathBuf>) -> Option<PathBuf> {
    directory.filter(|path| path.is_absolute() && path.is_dir())
}

/// Sets (or clears, so a host environment value cannot leak through) the
/// worker's OCR output-retention directory.
fn configure_ocr_retention(command: &mut std::process::Command, directory: Option<PathBuf>) {
    match sanitize_ocr_retention_directory(directory) {
        Some(directory) => {
            command.env(fm_semantic_docling::OCRMYPDF_RETAIN_DIR_ENV, directory);
        }
        None => {
            command.env_remove(fm_semantic_docling::OCRMYPDF_RETAIN_DIR_ENV);
        }
    }
}

/// Resolves the currently active production worker generation at launch time.
pub type ManagedWorkerResolver = Arc<dyn Fn() -> Result<ManagedWorkerLaunch, String> + Send + Sync>;

/// Discovers or starts the one per-user worker on demand.
pub struct WorkerConnector {
    endpoint: Endpoint,
    source: ConnectorSource,
}

impl WorkerConnector {
    /// Uses an administrator-provisioned endpoint and secret without spawning.
    #[must_use]
    pub fn provisioned(endpoint: Endpoint, secret: LaunchSecret) -> Self {
        Self {
            endpoint,
            source: ConnectorSource::Provisioned(secret),
        }
    }

    /// Joins the desktop host's already-running worker through its owner-only
    /// runtime directory.
    ///
    /// The connector never launches, replaces, or shuts down that worker: when
    /// the desktop host is not serving one, [`Self::connect`] reports the
    /// endpoint as absent. It authenticates with the same per-launch secret
    /// file the desktop host writes, so only the same OS user can attach.
    #[must_use]
    pub fn attached(runtime_directory: &Path) -> Self {
        Self {
            endpoint: Endpoint::for_runtime_directory(runtime_directory),
            source: ConnectorSource::Attached {
                runtime_directory: runtime_directory.to_owned(),
            },
        }
    }

    /// Reports whether this connector joins a worker owned by another host
    /// process, which callers must then never stop or restart.
    #[must_use]
    pub const fn is_attached(&self) -> bool {
        matches!(self.source, ConnectorSource::Attached { .. })
    }

    /// Creates an on-demand desktop launcher.
    #[must_use]
    pub fn desktop(runtime_directory: &Path, executable: &Path) -> Self {
        Self {
            endpoint: Endpoint::for_runtime_directory(runtime_directory),
            source: ConnectorSource::Desktop {
                runtime_directory: runtime_directory.to_owned(),
                executable: executable.to_owned(),
                idle_timeout: Duration::from_secs(30),
                startup_timeout: Duration::from_secs(2),
                managed_worker: None,
                developer_managed_worker: None,
                developer_data_directory: None,
                developer_native_library_directory: None,
                developer_model_pack: None,
                developer_ocr_executable: None,
                developer_ocr_retention: None,
            },
        }
    }

    /// Creates an on-demand production worker launcher from host-verified installed components.
    #[must_use]
    pub fn desktop_managed(
        runtime_directory: &Path,
        executable: &Path,
        data_directory: &Path,
        native_library_directory: &Path,
        model_pack: &Path,
    ) -> Self {
        let launch = ManagedWorkerLaunch::new(
            executable.to_owned(),
            data_directory.to_owned(),
            native_library_directory.to_owned(),
            model_pack.to_owned(),
        );
        Self::desktop_managed_resolved(runtime_directory, Arc::new(move || Ok(launch.clone())))
    }

    /// Creates a lazy production launcher that resolves verified active paths per launch.
    #[must_use]
    pub fn desktop_managed_resolved(
        runtime_directory: &Path,
        resolver: ManagedWorkerResolver,
    ) -> Self {
        let mut connector = Self::desktop(runtime_directory, Path::new(""))
            .with_startup_timeout(Duration::from_secs(30));
        if let ConnectorSource::Desktop { managed_worker, .. } = &mut connector.source {
            *managed_worker = Some(resolver);
        }
        connector
    }

    /// Creates an on-demand developer worker launcher with host-owned data and
    /// optional catalog-installed native-library directories.
    ///
    /// The native directory is prepended to `DYLD_LIBRARY_PATH` on macOS,
    /// `LD_LIBRARY_PATH` on Linux, or `PATH` on Windows for the child only.
    #[must_use]
    pub fn desktop_developer(
        runtime_directory: &Path,
        executable: &Path,
        data_directory: &Path,
        native_library_directory: Option<&Path>,
    ) -> Self {
        let connector = Self::desktop(runtime_directory, executable)
            .with_developer_data_directory(data_directory)
            .with_startup_timeout(Duration::from_secs(30));
        if let Some(directory) = native_library_directory {
            connector.with_developer_native_library_directory(directory)
        } else {
            connector
        }
    }

    /// Overrides the launched worker's last-client idle timeout.
    #[must_use]
    pub fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        if let ConnectorSource::Desktop { idle_timeout, .. } = &mut self.source {
            *idle_timeout = timeout;
        }
        self
    }

    /// Overrides how long a launched worker may take to bind its endpoint.
    #[must_use]
    pub fn with_startup_timeout(mut self, timeout: Duration) -> Self {
        if let ConnectorSource::Desktop {
            startup_timeout, ..
        } = &mut self.source
        {
            *startup_timeout = timeout;
        }
        self
    }

    /// Passes an explicit local data root to a developer-bundle worker.
    ///
    /// The external worker rejects this argument unless it was compiled with
    /// the opt-in `developer-bundle` feature.
    #[must_use]
    pub fn with_developer_data_directory(mut self, directory: &Path) -> Self {
        if let ConnectorSource::Desktop {
            developer_data_directory,
            ..
        } = &mut self.source
        {
            *developer_data_directory = Some(directory.to_owned());
        }
        self
    }

    /// Configures the host-verified native-library directory inherited by an
    /// explicitly launched developer worker.
    #[must_use]
    pub fn with_developer_native_library_directory(mut self, directory: &Path) -> Self {
        if let ConnectorSource::Desktop {
            developer_native_library_directory,
            ..
        } = &mut self.source
        {
            *developer_native_library_directory = Some(directory.to_owned());
        }
        self
    }

    /// Configures how the host resolves the activated developer model pack at
    /// launch time.
    ///
    /// The resolver runs in the host process immediately before spawning the
    /// worker, so a model installed after startup is picked up without
    /// rebuilding the connector.
    #[must_use]
    pub fn with_developer_model_pack_resolver(
        mut self,
        resolver: DeveloperModelPackResolver,
    ) -> Self {
        if let ConnectorSource::Desktop {
            developer_model_pack,
            ..
        } = &mut self.source
        {
            *developer_model_pack = Some(resolver);
        }
        self
    }

    /// Uses host consent and safe discovery instead of the legacy developer environment opt-in.
    #[must_use]
    pub fn with_developer_ocr_executable_resolver(
        mut self,
        resolver: DeveloperOcrExecutableResolver,
    ) -> Self {
        if let ConnectorSource::Desktop {
            developer_ocr_executable,
            ..
        } = &mut self.source
        {
            *developer_ocr_executable = Some(resolver);
        }
        self
    }

    /// Resolves, at launch time, the host-private directory in which developer
    /// workers retain OCR output for host-side verification and replacement.
    #[must_use]
    pub fn with_developer_ocr_retention_resolver(
        mut self,
        resolver: OcrRetentionDirectoryResolver,
    ) -> Self {
        if let ConnectorSource::Desktop {
            developer_ocr_retention,
            ..
        } = &mut self.source
        {
            *developer_ocr_retention = Some(resolver);
        }
        self
    }

    /// Selects a host-verified original-file development model at launch time.
    #[must_use]
    pub fn with_developer_managed_worker_resolver(
        mut self,
        resolver: DeveloperManagedWorkerResolver,
    ) -> Self {
        if let ConnectorSource::Desktop {
            developer_managed_worker,
            ..
        } = &mut self.source
        {
            *developer_managed_worker = Some(resolver);
        }
        self
    }

    /// Connects only to an already-running worker, never starting one.
    ///
    /// Hosts use this to act on a worker that is currently serving — for
    /// example to stop it after the active model changed — without launching a
    /// process merely to shut it down again.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, or protocol error. An absent
    /// or stale endpoint is reported as `Ok(None)` rather than an error.
    pub async fn connect_existing(&self) -> Result<Option<WorkerClient>, ClientError> {
        match &self.source {
            ConnectorSource::Provisioned(secret) => {
                match WorkerClient::connect(&self.endpoint, secret.clone()).await {
                    Ok(client) => Ok(Some(client)),
                    Err(error) if endpoint_is_absent_or_stale(&error) => Ok(None),
                    Err(error) => Err(error),
                }
            }
            ConnectorSource::Desktop {
                runtime_directory, ..
            }
            | ConnectorSource::Attached { runtime_directory } => {
                if !runtime_directory.is_dir() {
                    return Ok(None);
                }
                discover_desktop_worker(&self.endpoint, &runtime_directory.join("launch.secret"))
                    .await
            }
        }
    }

    /// Waits until an acknowledged worker shutdown has released its endpoint.
    ///
    /// # Errors
    ///
    /// Returns a typed discovery failure or [`ClientError::ShutdownTimedOut`]
    /// when the endpoint remains live for the whole deadline.
    pub async fn wait_until_stopped(&self, timeout: Duration) -> Result<(), ClientError> {
        tokio::time::timeout(timeout, async {
            loop {
                if self.connect_existing().await?.is_none()
                    && !self.endpoint.exists()
                    && self.worker_process_marker_is_released()
                {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .map_err(|_| ClientError::ShutdownTimedOut)?
    }

    fn worker_process_marker_is_released(&self) -> bool {
        match &self.source {
            ConnectorSource::Provisioned(_) => true,
            ConnectorSource::Desktop {
                runtime_directory, ..
            }
            | ConnectorSource::Attached { runtime_directory } => {
                !runtime_directory.join("worker.pid").exists()
            }
        }
    }

    /// Reuses a running desktop worker. A worker launched with a managed or developer
    /// configuration is reused only when it was started from the same launch identity; a
    /// changed launch (new executable, model or pack) retires it, as before.
    async fn reuse_existing_client(
        &self,
        client: WorkerClient,
        identity: &str,
    ) -> Result<Option<WorkerClient>, ClientError> {
        let requires_fresh_launch = match &self.source {
            ConnectorSource::Desktop {
                runtime_directory,
                managed_worker,
                developer_managed_worker,
                developer_model_pack,
                ..
            } if managed_worker.is_some()
                || developer_managed_worker.is_some()
                || developer_model_pack.is_some() =>
            {
                read_launch_identity(runtime_directory).as_deref() != Some(identity)
            }
            _ => false,
        };
        if !requires_fresh_launch {
            return Ok(Some(client));
        }
        match client.shutdown(Duration::from_secs(10)).await {
            // Other clients (for example a photo job's concurrent stages) keep the worker in use.
            // Retiring it would fail every request until they leave, so the running worker is
            // kept; a changed launch takes effect once it is idle.
            Err(ClientError::ShutdownBlocked { .. }) => Ok(Some(client)),
            Err(error) => Err(error),
            Ok(()) => {
                drop(client);
                self.wait_until_stopped(Duration::from_secs(12)).await?;
                Ok(None)
            }
        }
    }

    /// Connects to a provisioned worker or discovers/starts the desktop worker.
    ///
    /// Concurrent callers serialize launch through an owner-only filesystem
    /// lock and re-check discovery after acquiring it.
    ///
    /// # Errors
    ///
    /// Returns a typed launch, transport, authentication, or protocol error.
    pub async fn connect(&self) -> Result<WorkerClient, ClientError> {
        match &self.source {
            ConnectorSource::Provisioned(secret) => {
                WorkerClient::connect(&self.endpoint, secret.clone()).await
            }
            ConnectorSource::Attached { .. } => self.connect_existing().await?.ok_or_else(|| {
                ClientError::Io(io::Error::new(
                    io::ErrorKind::NotFound,
                    "the desktop host is not running a semantic worker",
                ))
            }),
            ConnectorSource::Desktop {
                runtime_directory,
                executable,
                idle_timeout,
                startup_timeout,
                managed_worker,
                developer_managed_worker,
                developer_data_directory,
                developer_native_library_directory,
                developer_model_pack,
                developer_ocr_executable,
                developer_ocr_retention,
            } => {
                ensure_runtime_directory(runtime_directory)?;
                let secret_path = runtime_directory.join("launch.secret");
                let managed_launch = if let Some(resolver) = managed_worker.as_ref() {
                    Some(resolve_managed_worker(resolver)?)
                } else if let Some(resolver) = developer_managed_worker.as_ref() {
                    resolver()
                        .map_err(ClientError::InvalidManagedComponents)?
                        .map(validate_managed_launch)
                        .transpose()?
                } else {
                    None
                };
                #[cfg(feature = "gemma-launch")]
                let managed_launch = managed_launch.map(|launch| {
                    launch.with_host_cpu_override(
                        std::env::var_os(gemma_launch::GEMMA_FORCE_CPU_ENV).as_deref(),
                    )
                });
                let identity = launch_identity(
                    executable,
                    managed_launch.as_ref(),
                    resolve_developer_model_pack(developer_model_pack.as_ref())?.as_deref(),
                );
                let mut retired_existing_developer_worker = false;
                if let Some(client) = discover_desktop_worker(&self.endpoint, &secret_path).await? {
                    if let Some(client) = self.reuse_existing_client(client, &identity).await? {
                        return Ok(client);
                    }
                    retired_existing_developer_worker = true;
                }

                let lock_path = runtime_directory.join("launch.lock");
                let lock = std::fs::OpenOptions::new()
                    .create(true)
                    .read(true)
                    .write(true)
                    .truncate(false)
                    .open(lock_path)?;
                secure_file(&lock)?;
                let lock = tokio::task::spawn_blocking(move || {
                    fs2::FileExt::lock_exclusive(&lock)?;
                    Ok::<_, io::Error>(lock)
                })
                .await
                .map_err(|error| io::Error::other(error.to_string()))??;

                if !retired_existing_developer_worker
                    && let Some(client) =
                        discover_desktop_worker(&self.endpoint, &secret_path).await?
                    && let Some(client) = self.reuse_existing_client(client, &identity).await?
                {
                    drop(lock);
                    return Ok(client);
                }

                let launch_executable = managed_launch
                    .as_ref()
                    .map_or(executable.as_path(), |launch| launch.executable.as_path());
                let secret = LaunchSecret::generate();
                write_secret_file(&secret_path, &secret)?;
                let mut command = std::process::Command::new(launch_executable);
                command
                    .arg("--runtime-dir")
                    .arg(runtime_directory)
                    .arg("--idle-timeout-ms")
                    .arg(idle_timeout.as_millis().to_string());
                if let Some(launch) = &managed_launch {
                    command.args(managed_launch_arguments(launch));
                } else if let Some(directory) = developer_data_directory {
                    command.arg("--developer-data-dir").arg(directory);
                    if let Some(pack) = resolve_developer_model_pack(developer_model_pack.as_ref())?
                    {
                        command.arg("--developer-model-pack").arg(pack);
                    }
                    if let Some(resolver) = developer_ocr_executable {
                        configure_developer_ocr(&mut command, resolver);
                    }
                }
                configure_ocr_retention(
                    &mut command,
                    match &managed_launch {
                        Some(launch) => launch.ocr_retention_directory.clone(),
                        None => developer_ocr_retention
                            .as_ref()
                            .and_then(|resolve| resolve()),
                    },
                );
                if let Some(directory) = managed_launch
                    .as_ref()
                    .map(|launch| &launch.native_library_directory)
                    .or(developer_native_library_directory.as_ref())
                {
                    configure_developer_native_library(&mut command, directory)?;
                }
                let child = command
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(
                        if managed_launch.as_ref().is_some_and(|launch| {
                            #[cfg(feature = "gemma-launch")]
                            {
                                matches!(launch.model, ManagedModel::Gemma { .. })
                            }
                            #[cfg(not(feature = "gemma-launch"))]
                            {
                                let _ = launch;
                                false
                            }
                        }) {
                            Stdio::inherit()
                        } else {
                            Stdio::null()
                        },
                    )
                    .spawn()?;
                spawn_child_reaper(child);
                write_launch_identity(runtime_directory, &identity)?;

                let deadline = tokio::time::Instant::now() + *startup_timeout;
                let last_error = loop {
                    match WorkerClient::connect(&self.endpoint, secret.clone()).await {
                        Ok(client) => {
                            drop(lock);
                            return Ok(client);
                        }
                        Err(error)
                            if endpoint_is_absent_or_stale(&error)
                                || matches!(error, ClientError::InsecureEndpoint) =>
                        {
                            if tokio::time::Instant::now() >= deadline {
                                break error;
                            }
                        }
                        Err(error) => {
                            drop(lock);
                            return Err(error);
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                };
                drop(lock);
                Err(last_error)
            }
        }
    }
}

fn configure_developer_native_library(
    command: &mut std::process::Command,
    directory: &Path,
) -> Result<(), io::Error> {
    let Some(variable) = developer_library_path_variable() else {
        return Ok(());
    };
    let mut paths = vec![directory.to_owned()];
    if let Some(inherited) = std::env::var_os(variable) {
        paths.extend(std::env::split_paths(&inherited));
    }
    let value = std::env::join_paths(paths).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid developer native-library directory: {error}"),
        )
    })?;
    command.env(variable, value);
    Ok(())
}

const fn developer_library_path_variable() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("DYLD_LIBRARY_PATH")
    } else if cfg!(target_os = "linux") {
        Some("LD_LIBRARY_PATH")
    } else if cfg!(windows) {
        Some("PATH")
    } else {
        None
    }
}

/// Accepts only an absolute host-resolved path to an existing regular file.
///
/// A resolver that has nothing installed yet, or that returns a relative or
/// missing path, launches the worker without a model rather than handing it an
/// unusable argument.
fn resolve_developer_model_pack(
    resolver: Option<&DeveloperModelPackResolver>,
) -> Result<Option<PathBuf>, ClientError> {
    let Some(resolver) = resolver else {
        return Ok(None);
    };
    let Some(pack) = resolver().map_err(ClientError::InvalidDeveloperModelPack)? else {
        return Ok(None);
    };
    if !pack.is_absolute() {
        return Err(ClientError::InvalidDeveloperModelPack(format!(
            "resolved path is not absolute: {}",
            pack.display()
        )));
    }
    let metadata = std::fs::metadata(&pack).map_err(|error| {
        ClientError::InvalidDeveloperModelPack(format!(
            "cannot inspect {}: {error}",
            pack.display()
        ))
    })?;
    if !metadata.is_file() {
        return Err(ClientError::InvalidDeveloperModelPack(format!(
            "resolved path is not a regular file: {}",
            pack.display()
        )));
    }
    Ok(Some(pack))
}

fn resolve_managed_worker(
    resolver: &ManagedWorkerResolver,
) -> Result<ManagedWorkerLaunch, ClientError> {
    validate_managed_launch(resolver().map_err(ClientError::InvalidManagedComponents)?)
}

fn validate_managed_launch(
    mut launch: ManagedWorkerLaunch,
) -> Result<ManagedWorkerLaunch, ClientError> {
    for (label, path, file) in [
        ("worker executable", &launch.executable, true),
        ("semantic data directory", &launch.data_directory, false),
        (
            "native runtime directory",
            &launch.native_library_directory,
            false,
        ),
    ] {
        if !path.is_absolute() {
            return Err(ClientError::InvalidManagedComponents(format!(
                "{label} path is not absolute: {}",
                path.display()
            )));
        }
        if file && !path.is_file() {
            return Err(ClientError::InvalidManagedComponents(format!(
                "{label} is not an installed regular file: {}",
                path.display()
            )));
        }
        if !file && label == "native runtime directory" && !path.is_dir() {
            return Err(ClientError::InvalidManagedComponents(format!(
                "{label} is not an installed directory: {}",
                path.display()
            )));
        }
    }
    match &launch.model {
        ManagedModel::Pack(path) => {
            if !path.is_absolute() || !path.is_file() {
                return Err(ClientError::InvalidManagedComponents(format!(
                    "model pack must be an installed absolute regular file: {}",
                    path.display()
                )));
            }
        }
        #[cfg(feature = "gemma-launch")]
        ManagedModel::Gemma {
            files, dimensions, ..
        } => {
            if ![128, 256, 512, 768].contains(dimensions) {
                return Err(ClientError::InvalidManagedComponents(
                    "unsupported Gemma dimensions".into(),
                ));
            }
            for (label, path) in [
                ("Gemma weights", &files.weights),
                ("Gemma tokenizer", &files.tokenizer),
                ("Gemma config", &files.config),
                ("Gemma visual processor", &files.visual_processor),
                ("Gemma audio processor", &files.audio_processor),
            ] {
                if !path.is_absolute()
                    || !std::fs::symlink_metadata(path)
                        .is_ok_and(|metadata| metadata.file_type().is_file())
                {
                    return Err(ClientError::InvalidManagedComponents(format!(
                        "{label} must be an installed absolute regular file: {}",
                        path.display()
                    )));
                }
            }
        }
    }
    // Optional OCR remediation must never block the worker: a missing or stale
    // executable is dropped here so the worker launches without OCR rather than
    // failing the whole semantic capability. It is re-checked at launch time
    // because discovery ran earlier and the file may have changed since.
    launch.ocrmypdf_executable = sanitize_ocrmypdf_executable(launch.ocrmypdf_executable);
    launch.ocr_retention_directory =
        sanitize_ocr_retention_directory(launch.ocr_retention_directory);
    // A stale or relative face pack launches the worker without faces rather than failing it.
    launch.face_models = launch.face_models.filter(|models| {
        models.detector.path.is_absolute()
            && models.recogniser.path.is_absolute()
            && models.dimensions > 0
    });
    Ok(launch)
}

/// Builds the fixed, typed worker arguments for one managed launch.
///
/// The OCRmyPDF executable is passed only as this trusted, host-resolved
/// argument. It never originates in a frontend request, and the worker never
/// consults an environment override for it in this managed mode.
fn managed_launch_arguments(launch: &ManagedWorkerLaunch) -> Vec<std::ffi::OsString> {
    let mut arguments = vec![
        std::ffi::OsString::from("--semantic-data-dir"),
        launch.data_directory.clone().into_os_string(),
    ];
    match &launch.model {
        ManagedModel::Pack(path) => {
            arguments.push("--semantic-model-pack".into());
            arguments.push(path.clone().into_os_string());
        }
        #[cfg(feature = "gemma-launch")]
        ManagedModel::Gemma {
            files,
            dimensions,
            media,
        } => {
            for (flag, path) in [
                ("--gemma-weights", &files.weights),
                ("--gemma-tokenizer", &files.tokenizer),
                ("--gemma-config", &files.config),
                ("--gemma-visual-processor", &files.visual_processor),
                ("--gemma-audio-processor", &files.audio_processor),
            ] {
                arguments.push(flag.into());
                arguments.push(path.clone().into_os_string());
            }
            arguments.push("--gemma-dimensions".into());
            arguments.push(dimensions.to_string().into());
            for (enabled, flag) in [
                (media.images, "--gemma-images"),
                (media.audio, "--gemma-audio"),
                (media.video, "--gemma-video"),
            ] {
                if enabled {
                    arguments.push(flag.into());
                }
            }
            if launch.development_cpu_images {
                arguments.push("--gemma-cpu-images".into());
            } else if launch.forced_cpu {
                arguments.push(crate::gemma_launch::GEMMA_FORCE_CPU_FLAG.into());
            }
        }
    }
    if let Some(executable) = &launch.ocrmypdf_executable {
        arguments.push(std::ffi::OsString::from("--ocrmypdf-executable"));
        arguments.push(executable.clone().into_os_string());
    }
    if let Some(models) = &launch.face_models
        && let Ok(json) = serde_json::to_string(models)
    {
        arguments.push(std::ffi::OsString::from("--faces-models"));
        arguments.push(json.into());
    }
    arguments
}

fn configure_developer_ocr(
    command: &mut std::process::Command,
    resolver: &DeveloperOcrExecutableResolver,
) {
    command.env_remove(fm_semantic_docling::OCRMYPDF_ENABLED_ENV);
    if let Some(path) = sanitize_ocrmypdf_executable(resolver()) {
        command.arg("--ocrmypdf-executable").arg(path);
    }
}

#[cfg(test)]
mod developer_connector_tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::ffi::OsStrExt as _;

    #[test]
    fn developer_ocr_launch_uses_only_the_host_resolver() {
        let directory = tempfile::tempdir().expect("directory");
        let executable = directory.path().join("ocrmypdf");
        std::fs::write(&executable, b"#!/bin/sh\n").expect("executable");
        let selected = Arc::new(std::sync::Mutex::new(None::<PathBuf>));
        let current = Arc::clone(&selected);
        let resolver: DeveloperOcrExecutableResolver =
            Arc::new(move || current.lock().expect("selection").clone());

        let mut disabled = std::process::Command::new("worker");
        configure_developer_ocr(&mut disabled, &resolver);
        assert!(disabled.get_args().next().is_none());
        assert!(disabled.get_envs().any(|(key, value)| {
            key == fm_semantic_docling::OCRMYPDF_ENABLED_ENV && value.is_none()
        }));

        *selected.lock().expect("selection") = Some(executable.clone());
        let mut enabled = std::process::Command::new("worker");
        configure_developer_ocr(&mut enabled, &resolver);
        assert_eq!(
            enabled.get_args().collect::<Vec<_>>(),
            vec![
                std::ffi::OsStr::new("--ocrmypdf-executable"),
                executable.as_os_str()
            ]
        );

        *selected.lock().expect("selection") = Some(directory.path().join("missing"));
        let mut stale = std::process::Command::new("worker");
        configure_developer_ocr(&mut stale, &resolver);
        assert!(stale.get_args().next().is_none());
    }

    #[test]
    fn ocr_retention_directory_is_set_only_for_an_absolute_existing_directory() {
        let directory = tempfile::tempdir().expect("directory");
        let variable = std::ffi::OsStr::new(fm_semantic_docling::OCRMYPDF_RETAIN_DIR_ENV);

        let mut enabled = std::process::Command::new("worker");
        configure_ocr_retention(&mut enabled, Some(directory.path().to_owned()));
        assert!(
            enabled
                .get_envs()
                .any(|(key, value)| key == variable && value == Some(directory.path().as_os_str()))
        );

        for rejected in [
            None,
            Some(PathBuf::from("relative")),
            Some(directory.path().join("missing")),
        ] {
            let mut command = std::process::Command::new("worker");
            configure_ocr_retention(&mut command, rejected);
            assert!(
                command
                    .get_envs()
                    .any(|(key, value)| key == variable && value.is_none()),
                "an inherited value must be removed"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn long_runtime_directories_use_a_short_per_user_socket_path() {
        let runtime = Path::new("/Users/qualification-user/qualification-profiles").join(
            "procyon-semantic-alpha/Library/Application Support/procyon/semantic/worker-runtime",
        );

        let Endpoint::Unix(path) = Endpoint::for_runtime_directory(&runtime);

        assert!(path.as_os_str().as_bytes().len() <= 96);
        assert!(path.starts_with("/tmp"));
        assert_eq!(path.file_name().unwrap(), "worker.sock");
        assert_eq!(
            Endpoint::for_runtime_directory(&runtime),
            Endpoint::for_runtime_directory(&runtime)
        );
    }

    #[test]
    fn managed_launch_passes_a_discovered_ocrmypdf_executable_as_a_fixed_argument() {
        let directory = tempfile::tempdir().expect("directory");
        let data = directory.path().join("data");
        let model = directory.path().join("model-pack");
        let executable = directory.path().join("ocrmypdf");
        std::fs::write(&executable, b"#!/bin/sh\n").expect("executable");

        let launch = ManagedWorkerLaunch::new(
            directory.path().join("worker"),
            data.clone(),
            directory.path().join("native"),
            model.clone(),
        )
        .with_ocrmypdf_executable(Some(executable.clone()));
        assert_eq!(
            launch.ocrmypdf_executable.as_deref(),
            Some(executable.as_path())
        );

        let arguments = managed_launch_arguments(&launch);
        assert_eq!(
            arguments,
            vec![
                std::ffi::OsString::from("--semantic-data-dir"),
                data.into_os_string(),
                std::ffi::OsString::from("--semantic-model-pack"),
                model.into_os_string(),
                std::ffi::OsString::from("--ocrmypdf-executable"),
                executable.into_os_string(),
            ]
        );
    }

    #[test]
    fn managed_launch_omits_ocr_argument_when_no_executable_is_supplied() {
        let directory = tempfile::tempdir().expect("directory");
        let launch = ManagedWorkerLaunch::new(
            directory.path().join("worker"),
            directory.path().join("data"),
            directory.path().join("native"),
            directory.path().join("model-pack"),
        );
        assert!(launch.ocrmypdf_executable.is_none());
        let arguments = managed_launch_arguments(&launch);
        assert!(
            !arguments
                .iter()
                .any(|argument| argument == "--ocrmypdf-executable"),
            "{arguments:?}"
        );
    }

    #[cfg(feature = "gemma-launch")]
    #[test]
    fn managed_gemma_launch_passes_five_original_files_and_refuses_missing_files() {
        use crate::gemma_launch::{GEMMA_FORCE_CPU_FLAG, GemmaMedia, GemmaNativeFiles};
        let directory = tempfile::tempdir().unwrap();
        let files = GemmaNativeFiles::from_directory(directory.path());
        for path in [
            &files.weights,
            &files.tokenizer,
            &files.config,
            &files.visual_processor,
            &files.audio_processor,
        ] {
            std::fs::write(path, b"original").unwrap();
        }
        let launch = ManagedWorkerLaunch::new_gemma(
            directory.path().join("worker"),
            directory.path().join("data"),
            directory.path().to_owned(),
            files,
            512,
            GemmaMedia {
                images: true,
                audio: false,
                video: true,
            },
        );
        let worker = directory.path().join("worker");
        std::fs::write(&worker, b"worker").unwrap();
        std::fs::create_dir_all(directory.path().join("data")).unwrap();
        let resolver: ManagedWorkerResolver = Arc::new(move || Ok(launch.clone()));
        let resolved = resolve_managed_worker(&resolver).unwrap();
        let arguments = managed_launch_arguments(&resolved);
        assert!(arguments.iter().any(|arg| arg == "--gemma-weights"));
        assert!(arguments.iter().any(|arg| arg == "--gemma-video"));
        assert!(!arguments.iter().any(|arg| arg == "--semantic-model-pack"));
        assert!(!arguments.iter().any(|arg| arg == "--gemma-cpu-images"));
        assert!(!arguments.iter().any(|arg| arg == GEMMA_FORCE_CPU_FLAG));
        let unset = resolved.clone().with_host_cpu_override(None);
        assert!(
            !managed_launch_arguments(&unset)
                .iter()
                .any(|arg| arg == GEMMA_FORCE_CPU_FLAG)
        );
        let forced = resolved
            .clone()
            .with_host_cpu_override(Some(std::ffi::OsStr::new("1")));
        assert!(
            managed_launch_arguments(&forced)
                .iter()
                .any(|arg| arg == GEMMA_FORCE_CPU_FLAG)
        );
        #[cfg(feature = "developer-bundle")]
        {
            let cpu_arguments =
                managed_launch_arguments(&resolved.clone().with_development_cpu_images());
            assert!(cpu_arguments.iter().any(|arg| arg == "--gemma-cpu-images"));
        }
        std::fs::remove_file(directory.path().join("tokenizer.json")).unwrap();
        assert!(matches!(
            resolve_managed_worker(&resolver),
            Err(ClientError::InvalidManagedComponents(_))
        ));
        for invalid in [PathBuf::from("relative"), directory.path().to_owned()] {
            let mut invalid_launch = resolved.clone();
            let ManagedModel::Gemma { files, .. } = &mut invalid_launch.model else {
                unreachable!()
            };
            files.weights = invalid;
            let bad: ManagedWorkerResolver = Arc::new(move || Ok(invalid_launch.clone()));
            assert!(matches!(
                resolve_managed_worker(&bad),
                Err(ClientError::InvalidManagedComponents(_))
            ));
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                directory.path().join("config.json"),
                directory.path().join("link"),
            )
            .unwrap();
            let mut invalid_launch = resolved.clone();
            let ManagedModel::Gemma { files, .. } = &mut invalid_launch.model else {
                unreachable!()
            };
            files.config = directory.path().join("link");
            let bad: ManagedWorkerResolver = Arc::new(move || Ok(invalid_launch.clone()));
            assert!(matches!(
                resolve_managed_worker(&bad),
                Err(ClientError::InvalidManagedComponents(_))
            ));
        }
    }

    #[test]
    fn a_relative_or_missing_ocr_executable_is_dropped_before_launch() {
        let directory = tempfile::tempdir().expect("directory");
        // Relative paths never reach the worker.
        assert!(sanitize_ocrmypdf_executable(Some(PathBuf::from("ocrmypdf"))).is_none());
        // Absent absolute paths never reach the worker.
        assert!(sanitize_ocrmypdf_executable(Some(directory.path().join("absent"))).is_none());
        // A directory is not a runnable executable.
        assert!(sanitize_ocrmypdf_executable(Some(directory.path().to_owned())).is_none());
        // An absolute regular file is kept verbatim.
        let executable = directory.path().join("ocrmypdf");
        std::fs::write(&executable, b"#!/bin/sh\n").expect("executable");
        assert_eq!(
            sanitize_ocrmypdf_executable(Some(executable.clone())),
            Some(executable)
        );
    }

    #[test]
    fn resolve_managed_worker_drops_a_stale_ocr_executable_but_keeps_the_launch() {
        let directory = tempfile::tempdir().expect("directory");
        let worker = directory.path().join("worker");
        std::fs::write(&worker, b"worker").expect("worker");
        let model = directory.path().join("model-pack");
        std::fs::write(&model, b"pack").expect("model");
        let native = directory.path().join("native");
        std::fs::create_dir_all(&native).expect("native");
        let data = directory.path().join("data");
        std::fs::create_dir_all(&data).expect("data");
        let stale = directory.path().join("was-uninstalled");

        let launch = ManagedWorkerLaunch {
            executable: worker,
            data_directory: data,
            native_library_directory: native,
            model: ManagedModel::Pack(model),
            ocrmypdf_executable: Some(stale),
            face_models: None,
            ocr_retention_directory: Some(directory.path().join("removed-retention")),
            #[cfg(feature = "gemma-launch")]
            development_cpu_images: false,
            #[cfg(feature = "gemma-launch")]
            forced_cpu: false,
        };
        let resolver: ManagedWorkerResolver = Arc::new(move || Ok(launch.clone()));
        let resolved = resolve_managed_worker(&resolver).expect("launch");
        assert!(resolved.ocrmypdf_executable.is_none());
        assert!(resolved.ocr_retention_directory.is_none());
    }

    #[test]
    fn only_absolute_existing_host_resolved_model_packs_reach_the_worker() {
        let directory = tempfile::tempdir().expect("directory");
        let pack = directory.path().join("model-pack");
        std::fs::write(&pack, b"pack").expect("pack");

        let installed = pack.clone();
        assert_eq!(
            resolve_developer_model_pack(Some(
                &(Arc::new(move || Ok(Some(installed.clone()))) as DeveloperModelPackResolver)
            ))
            .unwrap(),
            Some(pack)
        );
        assert!(resolve_developer_model_pack(None).unwrap().is_none());
        assert!(
            resolve_developer_model_pack(Some(
                &(Arc::new(|| Ok(None)) as DeveloperModelPackResolver)
            ))
            .unwrap()
            .is_none()
        );
        assert!(matches!(
            resolve_developer_model_pack(Some(
                &(Arc::new(|| Ok(Some(PathBuf::from("relative/model-pack"))))
                    as DeveloperModelPackResolver)
            )),
            Err(ClientError::InvalidDeveloperModelPack(_))
        ));
        let absent = directory.path().join("absent");
        assert!(matches!(
            resolve_developer_model_pack(Some(
                &(Arc::new(move || Ok(Some(absent.clone()))) as DeveloperModelPackResolver)
            )),
            Err(ClientError::InvalidDeveloperModelPack(_))
        ));
        let as_directory = directory.path().to_owned();
        assert!(matches!(
            resolve_developer_model_pack(Some(
                &(Arc::new(move || Ok(Some(as_directory.clone()))) as DeveloperModelPackResolver)
            )),
            Err(ClientError::InvalidDeveloperModelPack(_))
        ));
        assert!(matches!(
            resolve_developer_model_pack(Some(
                &(Arc::new(|| Err("durable state is unreadable".to_owned()))
                    as DeveloperModelPackResolver)
            )),
            Err(ClientError::InvalidDeveloperModelPack(message))
                if message == "durable state is unreadable"
        ));
    }

    #[test]
    fn developer_native_library_directory_is_first_in_the_child_search_path() {
        let Some(variable) = developer_library_path_variable() else {
            return;
        };
        let directory = Path::new("catalog-native-library");
        let mut command = std::process::Command::new("worker");
        configure_developer_native_library(&mut command, directory).expect("child environment");
        let value = command
            .get_envs()
            .find_map(|(key, value)| {
                (key == variable).then(|| value.expect("configured environment value").to_owned())
            })
            .expect("native-library environment");

        assert_eq!(
            std::env::split_paths(&value).next().as_deref(),
            Some(directory)
        );
    }
}

fn spawn_child_reaper(mut child: std::process::Child) {
    let task = tokio::task::spawn_blocking(move || {
        let _wait_result = child.wait();
    });
    drop(task);
}

async fn discover_desktop_worker(
    endpoint: &Endpoint,
    secret_path: &Path,
) -> Result<Option<WorkerClient>, ClientError> {
    match read_secret_file(secret_path) {
        Ok(secret) => match WorkerClient::connect(endpoint, secret).await {
            Ok(client) => Ok(Some(client)),
            Err(error) if endpoint_is_absent_or_stale(&error) => Ok(None),
            Err(error) => Err(error),
        },
        Err(ClientError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            match connect_local(endpoint).await {
                Ok(_) => Err(ClientError::InvalidSecretFile),
                Err(error) if endpoint_is_absent_or_stale(&error) => Ok(None),
                Err(error) => Err(error),
            }
        }
        Err(ClientError::InvalidSecretFile) => match connect_local(endpoint).await {
            Ok(_) => Err(ClientError::InvalidSecretFile),
            Err(error) if endpoint_is_absent_or_stale(&error) => Ok(None),
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    }
}

fn endpoint_is_absent_or_stale(error: &ClientError) -> bool {
    match error {
        ClientError::Io(error) | ClientError::Frame(FrameError::Io(error)) => {
            io_error_is_absent_or_stale(error)
        }
        ClientError::Disconnected => true,
        _ => false,
    }
}

fn io_error_is_absent_or_stale(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::AddrNotAvailable
            | io::ErrorKind::NotConnected
            | io::ErrorKind::BrokenPipe
    )
}

type BoxedIo = Box<dyn LocalIo>;

trait LocalIo: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T> LocalIo for T where T: AsyncRead + AsyncWrite + Unpin + Send {}

struct ConnectionWriter {
    transport: AsyncMutex<tokio::io::WriteHalf<BoxedIo>>,
    disconnected: CancellationToken,
}

struct ClientInner {
    writer: AsyncMutex<tokio::io::WriteHalf<BoxedIo>>,
    pending: Mutex<HashMap<u64, PendingResponse>>,
    next_id: AtomicU64,
    limits: RwLock<ProtocolLimits>,
    handles: AtomicUsize,
    close: CancellationToken,
}

#[derive(Clone)]
struct PendingResponse {
    sender: mpsc::Sender<v1::ServerFrame>,
    completed: Arc<AtomicBool>,
}

struct PendingRequest {
    inner: Arc<ClientInner>,
    correlation_id: u64,
    cancellation: Option<PendingCancellation>,
    completed: Arc<AtomicBool>,
}

struct PendingCancellation {
    session: v1::SessionContext,
    request_id: String,
}

impl PendingRequest {
    fn completed(&mut self) {
        self.completed.store(true, Ordering::Release);
        self.cancellation = None;
    }
}

impl Drop for PendingRequest {
    fn drop(&mut self) {
        self.inner
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.correlation_id);
        let Some(cancellation) = self.cancellation.take() else {
            return;
        };
        if self.completed.load(Ordering::Acquire) {
            return;
        }
        spawn_best_effort_cancellation(Arc::clone(&self.inner), cancellation);
    }
}

impl ClientInner {
    fn limits(&self) -> ProtocolLimits {
        *self
            .limits
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Reusable multiplexed client for one authenticated worker session.
pub struct WorkerClient {
    inner: Arc<ClientInner>,
    session: v1::SessionContext,
    session_expires_at: Option<tokio::time::Instant>,
    protocol_version: u32,
    capabilities: BTreeSet<v1::Capability>,
}

/// A host-facing semantic result detached from protobuf DTOs.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    /// Opaque document identifier.
    pub document_id: String,
    /// Deterministic fake relevance score.
    pub score: f64,
    /// Structured document metadata.
    pub metadata: BTreeMap<String, String>,
    /// Bounded matching excerpt.
    pub excerpt: String,
}

/// Stable concept-folder query carried over the authenticated worker channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptFolderQuery {
    /// Vocabulary owning the selected concepts.
    pub vocabulary_id: String,
    /// Pre-expanded stable concept URIs.
    pub concept_uris: Vec<String>,
    /// Optional enrolled-root scope.
    pub root_id: Option<String>,
    /// Optional workspace scope.
    pub workspace_id: Option<String>,
    /// Whether currently unavailable occurrences remain visible.
    pub include_unavailable: bool,
    /// Stable paging offset.
    pub offset: u64,
}

/// Tenant and library ownership for a host-provided ingestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestionScope {
    tenant_id: String,
    library_id: String,
}

impl IngestionScope {
    /// Creates an opaque tenant/library scope.
    pub fn new(tenant_id: impl Into<String>, library_id: impl Into<String>) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            library_id: library_id.into(),
        }
    }
}

/// Host-facing ingestion status detached from protobuf DTOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestionJobStatus {
    /// Opaque job identifier.
    pub job_id: String,
    /// Opaque document identifier.
    pub document_id: String,
    /// Current lifecycle state.
    pub state: IngestionState,
    /// Completed phase work units; zero when progress is not known.
    pub completed_units: u64,
    /// Failure, exclusion, or completed-job evidence-coverage detail.
    pub detail: Option<String>,
}

/// One validated, path-free ingestion request handed to a worker backend.
#[derive(Debug, Clone)]
pub struct WorkerIngestionInput {
    /// Stable request/job identity.
    pub job_id: String,
    /// Tenant boundary.
    pub tenant_id: String,
    /// Enrolled library.
    pub library_id: String,
    /// Opaque document identity.
    pub document_id: String,
    /// Trusted media type.
    pub media_type: String,
    /// Host-authorized consent for PDF image embeddings.
    pub pdf_images_consented: bool,
    /// Structured host metadata.
    pub metadata: BTreeMap<String, String>,
    /// Bounded source bytes.
    pub content: Vec<u8>,
    /// Isolated text conversion of a verified PDF spool, never accompanied by bytes.
    #[cfg(feature = "experimental-large-pdf")]
    pub pdf_text: Option<ingestion::PdfTextSource>,
}

/// Trusted media type and host-authorized PDF image choice for one ingestion.
#[derive(Debug, Clone, Copy)]
pub struct IngestionMedia<'a> {
    /// IANA media type.
    pub media_type: &'a str,
    /// Immutable library image choice for PDF content.
    pub pdf_images_consented: bool,
}

/// Durable worker-job snapshot returned through the protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerIngestionJob {
    /// Opaque document identity.
    pub document_id: String,
    /// Current lifecycle state.
    pub state: IngestionState,
    /// Stable detailed phase.
    pub phase: String,
    /// Completed work units.
    pub completed: u64,
    /// Total known work units.
    pub total: u64,
    /// Sanitized failure, if any.
    pub error: Option<String>,
    /// Non-fatal evidence-coverage omissions on completed jobs only.
    pub coverage_detail: Option<String>,
}

/// Injectable durable ingestion implementation used by the local IPC server.
pub trait WorkerIngestionBackend: Send + Sync {
    /// Durably queues path-free content and returns its stable job identity.
    fn enqueue(
        &self,
        input: WorkerIngestionInput,
        cancellation: CancellationToken,
    ) -> Result<String, String>;

    /// Reads a job only within its authenticated tenant/library scope.
    fn job(
        &self,
        tenant_id: &str,
        library_id: &str,
        job_id: &str,
    ) -> Result<Option<WorkerIngestionJob>, String>;
}

/// One path-free semantic query handed to the worker retrieval backend.
#[derive(Debug, Clone)]
pub struct WorkerQueryInput {
    /// Tenant boundary.
    pub tenant_id: String,
    /// Enrolled library.
    pub library_id: String,
    /// User query text.
    pub query: String,
    /// Model-owned text prompt role; legacy requests are search.
    pub intent: v1::QueryIntent,
    /// Stable concept-folder selection, when this is not a dense text query.
    pub concept_query: Option<ConceptFolderQuery>,
    /// Maximum file-primary results.
    pub maximum_results: u32,
}

/// Injectable dense retrieval implementation used by the local IPC server.
pub trait WorkerQueryBackend: Send + Sync {
    /// Executes one bounded, tenant-scoped query.
    fn query(
        &self,
        input: WorkerQueryInput,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchResult>, String>;
}

/// Injectable bounded knowledge retrieval used by the local IPC server.
///
/// The worker owns candidate retrieval and evidence materialization only. The
/// host keeps filesystem, consent, and planning authority and sends opaque
/// identifiers plus already-authorized filters.
pub trait WorkerKnowledgeBackend: Send + Sync {
    /// Reports full-text and query-embedding availability independently.
    fn capabilities(&self) -> knowledge_retrieval::KnowledgeCapabilities;

    /// Executes one bounded, tenant-scoped hybrid knowledge retrieval.
    ///
    /// # Errors
    ///
    /// Returns a typed capability, cancellation, or retrieval failure.
    fn search(
        &self,
        request: knowledge_retrieval::KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<knowledge_retrieval::KnowledgeRetrieval, knowledge_retrieval::KnowledgeRetrievalError>;
}

impl WorkerKnowledgeBackend for knowledge_retrieval::KnowledgeRetrievalService {
    fn capabilities(&self) -> knowledge_retrieval::KnowledgeCapabilities {
        Self::capabilities(self)
    }

    fn search(
        &self,
        request: knowledge_retrieval::KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<knowledge_retrieval::KnowledgeRetrieval, knowledge_retrieval::KnowledgeRetrievalError>
    {
        self.retrieve(request, cancellation)
    }
}

/// Host-facing ingestion lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestionState {
    /// Waiting for execution.
    Pending,
    /// Currently executing.
    Running,
    /// Finished successfully.
    Completed,
    /// Finished with an error.
    Failed,
    /// Cancelled before completion.
    Cancelled,
    /// Intentionally excluded from the derived index.
    Skipped,
}

/// Host-facing worker health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerHealth {
    /// Ready for work.
    Serving,
    /// Alive but temporarily degraded.
    Degraded,
    /// Finishing active atomic work before exit.
    Draining,
}

/// Host-facing scoped progress event detached from protobuf DTOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerProgressEvent {
    /// Opaque job identifier.
    pub operation_id: String,
    /// Stable phase name.
    pub phase: String,
}

impl Clone for WorkerClient {
    fn clone(&self) -> Self {
        self.inner.handles.fetch_add(1, Ordering::Relaxed);
        Self {
            inner: Arc::clone(&self.inner),
            session: self.session.clone(),
            session_expires_at: self.session_expires_at,
            protocol_version: self.protocol_version,
            capabilities: self.capabilities.clone(),
        }
    }
}

impl Drop for WorkerClient {
    fn drop(&mut self) {
        if self.inner.handles.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.inner.close.cancel();
        }
    }
}

impl fmt::Debug for WorkerClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkerClient")
            .field("protocol_version", &self.protocol_version)
            .field("session", &"[REDACTED]")
            .finish()
    }
}

impl WorkerClient {
    /// Connects, negotiates version one, and authenticates a reusable session.
    ///
    /// # Errors
    ///
    /// Returns typed local transport, compatibility, or authentication errors.
    pub async fn connect(endpoint: &Endpoint, secret: LaunchSecret) -> Result<Self, ClientError> {
        Self::connect_with_versions(endpoint, secret, 1, 1).await
    }

    /// Connects with an explicit inclusive caller protocol range.
    ///
    /// # Errors
    ///
    /// Returns typed local transport, compatibility, or authentication errors.
    pub async fn connect_with_versions(
        endpoint: &Endpoint,
        secret: LaunchSecret,
        minimum_version: u32,
        maximum_version: u32,
    ) -> Result<Self, ClientError> {
        let stream = connect_local(endpoint).await?;
        let (mut reader, writer) = tokio::io::split(stream);
        let inner = Arc::new(ClientInner {
            writer: AsyncMutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            limits: RwLock::new(ProtocolLimits::default()),
            handles: AtomicUsize::new(1),
            close: CancellationToken::new(),
        });
        let reader_inner = Arc::clone(&inner);
        tokio::spawn(async move {
            loop {
                let frame = tokio::select! {
                    () = reader_inner.close.cancelled() => break,
                    result = read_frame::<_, v1::ServerFrame>(
                        &mut reader,
                        reader_inner.limits().max_message_bytes(),
                    ) => match result {
                        Ok(frame) => frame,
                        Err(_) => break,
                    }
                };
                let pending = reader_inner
                    .pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&frame.correlation_id)
                    .cloned();
                if let Some(pending) = pending {
                    if matches!(
                        &frame.payload,
                        Some(
                            v1::server_frame::Payload::StreamEnd(_)
                                | v1::server_frame::Payload::Error(_)
                        )
                    ) {
                        pending.completed.store(true, Ordering::Release);
                    }
                    let correlation_id = frame.correlation_id;
                    if pending.sender.send(frame).await.is_err() {
                        reader_inner
                            .pending
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .remove(&correlation_id);
                    }
                }
            }
            reader_inner
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
        });
        let mut client = Self {
            inner,
            session: v1::SessionContext::default(),
            session_expires_at: None,
            protocol_version: 0,
            capabilities: BTreeSet::new(),
        };
        let negotiated = client
            .unary(v1::client_frame::Payload::Negotiate(v1::NegotiateRequest {
                minimum_version,
                maximum_version,
                requested_capabilities: all_capabilities(),
            }))
            .await?;
        let v1::server_frame::Payload::Negotiated(response) = negotiated else {
            return Err(ClientError::UnexpectedResponse);
        };
        if response.selected_version < minimum_version
            || response.selected_version > maximum_version
        {
            return Err(ClientError::InvalidNegotiatedVersion);
        }
        client.protocol_version = response.selected_version;
        client.capabilities = response
            .capabilities
            .iter()
            .filter_map(|value| v1::Capability::try_from(*value).ok())
            .filter(|capability| *capability != v1::Capability::Unspecified)
            .collect();
        let limits = response
            .limits
            .as_ref()
            .ok_or(ClientError::UnexpectedResponse)
            .and_then(|limits| ProtocolLimits::from_negotiated(limits).map_err(Into::into))?;
        *client
            .inner
            .limits
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = limits;
        let opened = client
            .unary(v1::client_frame::Payload::OpenSession(
                v1::OpenSessionRequest {
                    authentication_token: secret.as_bytes().to_vec(),
                },
            ))
            .await?;
        let v1::server_frame::Payload::SessionOpened(response) = opened else {
            return Err(ClientError::UnexpectedResponse);
        };
        client.session = v1::SessionContext {
            session_id: response.session_id,
            session_token: response.session_token,
        };
        client.session_expires_at = (response.expires_at_unix_ms != 0)
            .then(|| {
                tokio::time::Instant::now().checked_add(Duration::from_millis(
                    response.expires_at_unix_ms.saturating_sub(now_millis()),
                ))
            })
            .flatten();
        Ok(client)
    }

    /// Whether the authenticated session has reached the worker-issued deadline.
    #[must_use]
    pub fn session_is_expired(&self) -> bool {
        self.session_expires_at
            .is_some_and(|expires_at| tokio::time::Instant::now() >= expires_at)
    }

    /// Returns the negotiated protocol version.
    #[must_use]
    pub const fn protocol_version(&self) -> u32 {
        self.protocol_version
    }

    /// Whether the connected worker negotiated one optional capability.
    ///
    /// A rolling-compatible worker may speak this protocol version without
    /// implementing every optional capability, so callers must ask before
    /// issuing an optional RPC rather than inferring support from the version.
    #[must_use]
    pub fn supports(&self, capability: v1::Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// Maximum PDF source bytes offered by this authenticated worker session.
    #[must_use]
    pub fn max_pdf_ingestion_bytes(&self) -> u64 {
        self.inner.limits().max_ingestion_bytes("application/pdf")
    }

    /// Reads authenticated worker health.
    ///
    /// # Errors
    ///
    /// Returns a typed transport or remote protocol failure.
    pub async fn health(&self) -> Result<WorkerHealth, ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::Health(v1::HealthRequest {
                session: Some(self.session.clone()),
            }))
            .await?;
        match payload {
            v1::server_frame::Payload::Health(response) => {
                match v1::HealthStatus::try_from(response.status)
                    .unwrap_or(v1::HealthStatus::Unspecified)
                {
                    v1::HealthStatus::Serving => Ok(WorkerHealth::Serving),
                    v1::HealthStatus::Degraded => Ok(WorkerHealth::Degraded),
                    v1::HealthStatus::Draining => Ok(WorkerHealth::Draining),
                    v1::HealthStatus::Unspecified => Err(ClientError::UnexpectedResponse),
                }
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Executes one bounded hybrid knowledge retrieval over the authenticated
    /// channel.
    ///
    /// The caller owns planning and authorization: `request` already carries
    /// host-authorized tenant/library/root filters and bounded planned queries.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, capability, or protocol
    /// failure.
    pub async fn knowledge_search(
        &self,
        request_id: &str,
        request: &knowledge_retrieval::KnowledgeRetrievalRequest,
    ) -> Result<knowledge_retrieval::KnowledgeRetrieval, ClientError> {
        self.require_knowledge_capability()?;
        let payload = self
            .unary(v1::client_frame::Payload::KnowledgeSearch(
                knowledge_ipc::request_to_wire(
                    self.session.clone(),
                    request_id.to_owned(),
                    request,
                ),
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::KnowledgeResult(response) => {
                knowledge_ipc::response_from_wire(&response)
                    .map_err(|_| ClientError::UnexpectedResponse)
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Reports the worker's independent full-text and query-embedding
    /// availability without executing a retrieval.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, or protocol failure.
    pub async fn knowledge_capabilities(
        &self,
    ) -> Result<knowledge_retrieval::KnowledgeCapabilities, ClientError> {
        self.require_knowledge_capability()?;
        let payload = self
            .unary(v1::client_frame::Payload::KnowledgeCapabilities(
                v1::KnowledgeCapabilitiesRequest {
                    session: Some(self.session.clone()),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::KnowledgeCapabilities(capabilities) => {
                Ok(knowledge_retrieval::KnowledgeCapabilities {
                    full_text: capabilities.full_text,
                    query_embeddings: capabilities.query_embeddings,
                })
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Requests the active text embedding identity or embeds a bounded, path-free batch.
    ///
    /// # Errors
    ///
    /// Returns a typed failure if the worker lacks this capability, its model changed, or the
    /// authenticated request failed.
    pub async fn text_embeddings(
        &self,
        inputs: &[String],
        query: bool,
        expected_model: &str,
    ) -> Result<(String, Vec<Vec<f32>>), ClientError> {
        let capability = v1::Capability::TextEmbeddings;
        if !self.supports(capability) {
            return Err(ClientError::CapabilityUnavailable { capability });
        }
        let payload = self
            .unary(v1::client_frame::Payload::TextEmbeddings(
                v1::TextEmbeddingRequest {
                    session: Some(self.session.clone()),
                    request_id: format!(
                        "text-embedding-{}",
                        self.inner.next_id.fetch_add(1, Ordering::Relaxed)
                    ),
                    inputs: inputs.to_vec(),
                    query,
                    expected_model: expected_model.to_owned(),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::TextEmbeddings(response)
                if !response.model.is_empty()
                    && (expected_model.is_empty() || response.model == expected_model)
                    && response.vectors.len() == inputs.len()
                    && response.vectors.iter().all(|vector| {
                        !vector.values.is_empty()
                            && vector.values.iter().all(|value| value.is_finite())
                    }) =>
            {
                Ok((
                    response.model,
                    response
                        .vectors
                        .into_iter()
                        .map(|vector| vector.values)
                        .collect(),
                ))
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Runs one photo-vector operation (task 0425) for `scope`.
    ///
    /// # Errors
    ///
    /// A typed failure when the worker lacks the capability (an E5 library cannot embed images)
    /// or the request failed.
    pub async fn photo_vectors(
        &self,
        scope: IngestionScope,
        operation: v1::photo_vector_request::Operation,
    ) -> Result<v1::photo_vector_response::Result, ClientError> {
        let capability = v1::Capability::PhotoVectors;
        if !self.supports(capability) {
            return Err(ClientError::CapabilityUnavailable { capability });
        }
        let payload = self
            .unary(v1::client_frame::Payload::PhotoVectors(
                v1::PhotoVectorRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: scope.tenant_id,
                        library_id: scope.library_id,
                    }),
                    request_id: format!(
                        "photo-vectors-{}",
                        self.inner.next_id.fetch_add(1, Ordering::Relaxed)
                    ),
                    operation: Some(operation),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::PhotoVectors(response) => {
                response.result.ok_or(ClientError::UnexpectedResponse)
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Executes one corpus-theme operation over the authenticated channel.
    ///
    /// The caller owns authorization: the scope already lists the exact
    /// authorized sources. Analysis may run for minutes on a large corpus, so
    /// it uses the stream deadline.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, capability, or protocol
    /// failure.
    pub async fn corpus_themes(
        &self,
        request_id: &str,
        request: &corpus_theme_ipc::ThemeRequest,
    ) -> Result<corpus_theme_ipc::ThemeResponse, ClientError> {
        if !self.supports(v1::Capability::CorpusThemes) {
            return Err(ClientError::CapabilityUnavailable {
                capability: v1::Capability::CorpusThemes,
            });
        }
        let payload = corpus_theme_ipc::encode_request(request)
            .map_err(|_| ClientError::UnexpectedResponse)?;
        let responses = self
            .request(
                v1::client_frame::Payload::CorpusThemes(v1::CorpusThemesRequest {
                    session: Some(self.session.clone()),
                    request_id: request_id.to_owned(),
                    payload,
                }),
                DeadlineKind::Stream,
            )
            .await?;
        match responses.as_slice() {
            [v1::server_frame::Payload::CorpusThemes(response)] => {
                corpus_theme_ipc::decode_response(&response.payload)
                    .map_err(|_| ClientError::UnexpectedResponse)
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Rejects a knowledge RPC that an older compatible worker cannot serve.
    fn require_knowledge_capability(&self) -> Result<(), ClientError> {
        if self.supports(v1::Capability::KnowledgeSearch) {
            return Ok(());
        }
        Err(ClientError::CapabilityUnavailable {
            capability: v1::Capability::KnowledgeSearch,
        })
    }

    /// Streams one provider-neutral document into the fake ingestion engine.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn ingest(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        media_type: &str,
        content: Vec<u8>,
    ) -> Result<String, ClientError> {
        self.ingest_with_pdf_images(
            request_id,
            scope,
            document_id,
            metadata,
            IngestionMedia {
                media_type,
                pdf_images_consented: false,
            },
            content,
        )
        .await
    }

    /// Streams a document with its host-authorized PDF image consent.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn ingest_with_pdf_images(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        media: IngestionMedia<'_>,
        content: Vec<u8>,
    ) -> Result<String, ClientError> {
        let length = u64::try_from(content.len()).unwrap_or(u64::MAX);
        if length > self.inner.limits().max_stream_bytes() {
            return Err(ClientError::Remote {
                code: v1::ErrorCode::LimitExceeded,
                message: "ingestion stream exceeds its negotiated limit".to_owned(),
            });
        }
        self.ingest_reader(
            request_id,
            scope,
            document_id,
            metadata,
            media,
            std::io::Cursor::new(content),
            length,
            None,
        )
        .await
    }

    /// Streams a host-authorized PDF from a bounded reader without collecting it in memory.
    /// Verifies the complete SHA-256, declared length, and EOF before finishing the stream.
    /// Dropping this future cancels the outstanding worker request.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, integrity, cancellation, or limit error.
    #[expect(
        clippy::too_many_arguments,
        reason = "host-supplied PDF identity, consent, reader, and integrity are separate authority inputs"
    )]
    pub async fn ingest_pdf_reader<R: AsyncRead + Unpin>(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        pdf_images_consented: bool,
        reader: R,
        expected_bytes: u64,
        expected_sha256: [u8; 32],
    ) -> Result<String, ClientError> {
        self.ingest_reader(
            request_id,
            scope,
            document_id,
            metadata,
            IngestionMedia {
                media_type: "application/pdf",
                pdf_images_consented,
            },
            reader,
            expected_bytes,
            Some(expected_sha256),
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared implementation for legacy Vec and bounded PDF reader inputs"
    )]
    async fn ingest_reader<R: AsyncRead + Unpin>(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        media: IngestionMedia<'_>,
        mut reader: R,
        expected_bytes: u64,
        expected_sha256: Option<[u8; 32]>,
    ) -> Result<String, ClientError> {
        if expected_bytes > self.inner.limits().max_ingestion_bytes(media.media_type) {
            return Err(ClientError::Remote {
                code: v1::ErrorCode::LimitExceeded,
                message: "ingestion stream exceeds its negotiated limit".to_owned(),
            });
        }
        let deadline = deadline_after(self.inner.limits().deadline(DeadlineKind::Stream));
        let correlation_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let request_id = request_id.to_owned();
        let (mut receiver, mut pending_request) = self.register(
            correlation_id,
            Some(PendingCancellation {
                session: self.session.clone(),
                request_id: request_id.clone(),
            }),
        );
        let scope = Some(v1::ResourceScope {
            tenant_id: scope.tenant_id,
            library_id: scope.library_id,
        });
        self.send(
            correlation_id,
            v1::client_frame::Payload::Ingestion(v1::IngestionRequest {
                session: Some(self.session.clone()),
                scope: scope.clone(),
                request_id: request_id.clone(),
                payload: Some(v1::ingestion_request::Payload::Start(v1::IngestionStart {
                    document_id: document_id.to_owned(),
                    metadata: metadata
                        .into_iter()
                        .map(|(key, value)| v1::MetadataEntry { key, value })
                        .collect(),
                    media_type: media.media_type.to_owned(),
                    expected_content_bytes: expected_bytes,
                    pdf_images_consented: media.pdf_images_consented,
                    expected_sha256: expected_sha256.map_or_else(Vec::new, |hash| hash.to_vec()),
                })),
            }),
            deadline,
        )
        .await?;
        let chunk_size = self
            .inner
            .limits()
            .max_message_bytes()
            .saturating_sub(1024)
            .clamp(1, 1024 * 1024);
        let mut buffer = vec![0; chunk_size];
        let mut received = 0u64;
        let mut sequence = 0u64;
        let mut digest = Sha256::new();
        while received < expected_bytes {
            let remaining = usize::try_from(expected_bytes - received)
                .unwrap_or(usize::MAX)
                .min(chunk_size);
            let read = tokio::time::timeout_at(deadline, reader.read(&mut buffer[..remaining]))
                .await
                .map_err(|_| ClientError::Remote {
                    code: v1::ErrorCode::DeadlineExceeded,
                    message: "PDF reader deadline exceeded".to_owned(),
                })??;
            if read == 0 {
                return Err(ClientError::Remote {
                    code: v1::ErrorCode::InvalidRequest,
                    message: "source ended before declared length".to_owned(),
                });
            }
            if expected_sha256.is_some() {
                digest.update(&buffer[..read]);
            }
            received += read as u64;
            self.send_ingestion_chunk(
                correlation_id,
                scope.clone(),
                request_id.clone(),
                v1::FileContentChunk {
                    sequence,
                    content: buffer[..read].to_vec(),
                    end_of_stream: false,
                },
                deadline,
            )
            .await?;
            sequence = sequence
                .checked_add(1)
                .ok_or(ClientError::UnexpectedResponse)?;
        }
        let mut extra = [0u8; 1];
        let eof = tokio::time::timeout_at(deadline, reader.read(&mut extra))
            .await
            .map_err(|_| ClientError::Remote {
                code: v1::ErrorCode::DeadlineExceeded,
                message: "PDF reader deadline exceeded".to_owned(),
            })??;
        if eof != 0
            || expected_sha256.is_some_and(|expected| digest.finalize().as_slice() != expected)
        {
            return Err(ClientError::Remote {
                code: v1::ErrorCode::InvalidRequest,
                message: "PDF source length or SHA-256 changed while streaming".to_owned(),
            });
        }
        self.send_ingestion_chunk(
            correlation_id,
            scope,
            request_id,
            v1::FileContentChunk {
                sequence,
                content: Vec::new(),
                end_of_stream: true,
            },
            deadline,
        )
        .await?;
        let responses = self
            .collect(
                correlation_id,
                &mut receiver,
                deadline,
                &mut pending_request,
            )
            .await?;
        match responses.as_slice() {
            [v1::server_frame::Payload::IngestionAccepted(response)] => Ok(response.job_id.clone()),
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Executes a scoped query and collects its bounded result stream.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn query(
        &self,
        tenant_id: &str,
        library_id: &str,
        query: &str,
        maximum_results: u32,
    ) -> Result<Vec<SearchResult>, ClientError> {
        let request_id = format!(
            "query-{}",
            self.inner.next_id.fetch_add(1, Ordering::Relaxed)
        );
        self.query_with_request_id(&request_id, tenant_id, library_id, query, maximum_results)
            .await
    }

    /// Executes a scoped query with a caller-selected cancellation identifier.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn query_with_request_id(
        &self,
        request_id: &str,
        tenant_id: &str,
        library_id: &str,
        query: &str,
        maximum_results: u32,
    ) -> Result<Vec<SearchResult>, ClientError> {
        self.query_with_intent_and_request_id(
            request_id,
            tenant_id,
            library_id,
            query,
            maximum_results,
            v1::QueryIntent::Search,
        )
        .await
    }

    /// Executes a scoped text query with an explicit embedding prompt role.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn query_with_intent_and_request_id(
        &self,
        request_id: &str,
        tenant_id: &str,
        library_id: &str,
        query: &str,
        maximum_results: u32,
        intent: v1::QueryIntent,
    ) -> Result<Vec<SearchResult>, ClientError> {
        let payloads = self
            .request(
                v1::client_frame::Payload::Query(v1::QueryRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                    request_id: request_id.to_owned(),
                    query: query.to_owned(),
                    maximum_results,
                    concept_query: None,
                    intent: intent as i32,
                }),
                DeadlineKind::Stream,
            )
            .await?;
        Ok(payloads
            .into_iter()
            .filter_map(|payload| match payload {
                v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                    payload: Some(v1::query_event::Payload::Result(result)),
                }) => Some(SearchResult {
                    document_id: result.document_id,
                    score: result.score,
                    metadata: result
                        .metadata
                        .into_iter()
                        .map(|entry| (entry.key, entry.value))
                        .collect(),
                    excerpt: result.excerpt,
                }),
                _ => None,
            })
            .collect())
    }

    /// Executes a stable concept-folder query without embedding query text.
    pub async fn query_concepts_with_request_id(
        &self,
        request_id: &str,
        tenant_id: &str,
        library_id: &str,
        query: ConceptFolderQuery,
        maximum_results: u32,
    ) -> Result<Vec<SearchResult>, ClientError> {
        let payloads = self
            .request(
                v1::client_frame::Payload::Query(v1::QueryRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                    request_id: request_id.to_owned(),
                    query: String::new(),
                    maximum_results,
                    concept_query: Some(v1::ConceptQuery {
                        vocabulary_id: query.vocabulary_id,
                        concept_uris: query.concept_uris,
                        root_id: query.root_id,
                        workspace_id: query.workspace_id,
                        include_unavailable: query.include_unavailable,
                        offset: query.offset,
                    }),
                    intent: v1::QueryIntent::Search as i32,
                }),
                DeadlineKind::Stream,
            )
            .await?;
        Ok(payloads
            .into_iter()
            .filter_map(|payload| match payload {
                v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                    payload: Some(v1::query_event::Payload::Result(result)),
                }) => Some(SearchResult {
                    document_id: result.document_id,
                    score: result.score,
                    metadata: result
                        .metadata
                        .into_iter()
                        .map(|entry| (entry.key, entry.value))
                        .collect(),
                    excerpt: result.excerpt,
                }),
                _ => None,
            })
            .collect())
    }

    /// Requests prompt cancellation of an operation owned by this session.
    ///
    /// # Errors
    ///
    /// Returns a typed transport or remote protocol failure.
    pub async fn cancel(&self, request_id: &str) -> Result<bool, ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::Cancel(v1::CancelRequest {
                session: Some(self.session.clone()),
                request_id: request_id.to_owned(),
            }))
            .await?;
        match payload {
            v1::server_frame::Payload::Cancelled(response) => Ok(response.accepted),
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Reads one scoped ingestion job.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, or scope failure.
    pub async fn ingestion_job(
        &self,
        tenant_id: &str,
        library_id: &str,
        job_id: &str,
    ) -> Result<IngestionJobStatus, ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::GetIngestionJob(
                v1::IngestionJobRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                    job_id: job_id.to_owned(),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::IngestionJob(job) => {
                let completed = job.state == v1::JobState::Completed as i32;
                if (completed && job.error.is_some())
                    || (!completed && job.coverage_detail.is_some())
                {
                    return Err(ClientError::UnexpectedResponse);
                }
                Ok(IngestionJobStatus {
                    job_id: job.job_id,
                    document_id: job.document_id,
                    state: match v1::JobState::try_from(job.state)
                        .unwrap_or(v1::JobState::Unspecified)
                    {
                        v1::JobState::Pending => IngestionState::Pending,
                        v1::JobState::Running => IngestionState::Running,
                        v1::JobState::Completed => IngestionState::Completed,
                        v1::JobState::Failed => IngestionState::Failed,
                        v1::JobState::Cancelled => IngestionState::Cancelled,
                        v1::JobState::Skipped => IngestionState::Skipped,
                        v1::JobState::Unspecified => return Err(ClientError::UnexpectedResponse),
                    },
                    completed_units: job
                        .progress
                        .as_ref()
                        .map_or(0, |progress| progress.completed_units),
                    detail: if completed {
                        job.coverage_detail
                    } else {
                        job.error.map(|error| error.message)
                    },
                })
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Reads a finite, scoped snapshot of current worker events.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, or scope failure.
    pub async fn events_snapshot(
        &self,
        tenant_id: &str,
        library_id: &str,
    ) -> Result<Vec<WorkerProgressEvent>, ClientError> {
        let payloads = self
            .request(
                v1::client_frame::Payload::Events(v1::EventSubscription {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                }),
                DeadlineKind::Stream,
            )
            .await?;
        Ok(payloads
            .into_iter()
            .filter_map(|payload| match payload {
                v1::server_frame::Payload::WorkerEvent(v1::WorkerEvent {
                    payload: Some(v1::worker_event::Payload::Progress(progress)),
                }) => Some(WorkerProgressEvent {
                    operation_id: progress.operation_id,
                    phase: progress.phase,
                }),
                _ => None,
            })
            .collect())
    }

    /// Requests graceful worker shutdown.
    ///
    /// # Errors
    ///
    /// Returns a typed transport or remote protocol failure.
    pub async fn shutdown(&self, grace: Duration) -> Result<(), ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::Shutdown(v1::ShutdownRequest {
                session: Some(self.session.clone()),
                grace_period_ms: u64::try_from(grace.as_millis()).unwrap_or(u64::MAX),
            }))
            .await?;
        if matches!(
            &payload,
            v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse { draining: true, .. })
        ) {
            return Ok(());
        }
        if let v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse {
            draining: false,
            remaining_clients,
        }) = payload
        {
            return Err(ClientError::ShutdownBlocked { remaining_clients });
        }
        Err(ClientError::UnexpectedResponse)
    }

    async fn unary(
        &self,
        payload: v1::client_frame::Payload,
    ) -> Result<v1::server_frame::Payload, ClientError> {
        let mut responses = self.request(payload, DeadlineKind::Request).await?;
        if responses.len() == 1 {
            return Ok(responses.remove(0));
        }
        Err(ClientError::UnexpectedResponse)
    }

    async fn request(
        &self,
        payload: v1::client_frame::Payload,
        deadline_kind: DeadlineKind,
    ) -> Result<Vec<v1::server_frame::Payload>, ClientError> {
        let deadline = deadline_after(self.inner.limits().deadline(deadline_kind));
        let correlation_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let cancellation = match &payload {
            v1::client_frame::Payload::Query(request) => Some(PendingCancellation {
                session: self.session.clone(),
                request_id: request.request_id.clone(),
            }),
            v1::client_frame::Payload::KnowledgeSearch(request) => Some(PendingCancellation {
                session: self.session.clone(),
                request_id: request.request_id.clone(),
            }),
            v1::client_frame::Payload::CorpusThemes(request) => Some(PendingCancellation {
                session: self.session.clone(),
                request_id: request.request_id.clone(),
            }),
            v1::client_frame::Payload::TextEmbeddings(request) => Some(PendingCancellation {
                session: self.session.clone(),
                request_id: request.request_id.clone(),
            }),
            v1::client_frame::Payload::PhotoVectors(request) => Some(PendingCancellation {
                session: self.session.clone(),
                request_id: request.request_id.clone(),
            }),
            _ => None,
        };
        let (mut receiver, mut pending_request) = self.register(correlation_id, cancellation);
        self.send(correlation_id, payload, deadline).await?;
        self.collect(
            correlation_id,
            &mut receiver,
            deadline,
            &mut pending_request,
        )
        .await
    }

    fn register(
        &self,
        correlation_id: u64,
        cancellation: Option<PendingCancellation>,
    ) -> (mpsc::Receiver<v1::ServerFrame>, PendingRequest) {
        const RESPONSE_BUFFER_FRAMES: usize = 16;
        let (sender, receiver) = mpsc::channel(RESPONSE_BUFFER_FRAMES);
        let completed = Arc::new(AtomicBool::new(false));
        self.inner
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                correlation_id,
                PendingResponse {
                    sender,
                    completed: Arc::clone(&completed),
                },
            );
        (
            receiver,
            PendingRequest {
                inner: Arc::clone(&self.inner),
                correlation_id,
                cancellation,
                completed,
            },
        )
    }

    async fn send(
        &self,
        correlation_id: u64,
        payload: v1::client_frame::Payload,
        deadline: tokio::time::Instant,
    ) -> Result<(), ClientError> {
        let frame = v1::ClientFrame {
            correlation_id,
            payload: Some(payload),
        };
        let write = async {
            let mut writer = self.inner.writer.lock().await;
            write_frame(
                &mut *writer,
                &frame,
                self.inner.limits().max_message_bytes(),
            )
            .await
        };
        let result = tokio::select! {
            () = self.inner.close.cancelled() => Err(ClientError::Disconnected),
            result = tokio::time::timeout_at(deadline, write) => match result {
                Ok(result) => result.map_err(ClientError::from),
                Err(_) => Err(ClientError::Remote {
                    code: v1::ErrorCode::DeadlineExceeded,
                    message: "worker request deadline exceeded while writing".to_owned(),
                }),
            },
        };
        if result.is_err() {
            self.remove_pending(correlation_id);
            self.inner.close.cancel();
        }
        result
    }

    async fn send_ingestion_chunk(
        &self,
        correlation_id: u64,
        scope: Option<v1::ResourceScope>,
        request_id: String,
        chunk: v1::FileContentChunk,
        deadline: tokio::time::Instant,
    ) -> Result<(), ClientError> {
        self.send(
            correlation_id,
            v1::client_frame::Payload::Ingestion(v1::IngestionRequest {
                session: Some(self.session.clone()),
                scope,
                request_id,
                payload: Some(v1::ingestion_request::Payload::Chunk(chunk)),
            }),
            deadline,
        )
        .await
    }

    async fn collect(
        &self,
        correlation_id: u64,
        receiver: &mut mpsc::Receiver<v1::ServerFrame>,
        deadline: tokio::time::Instant,
        pending_request: &mut PendingRequest,
    ) -> Result<Vec<v1::server_frame::Payload>, ClientError> {
        let mut payloads = Vec::new();
        let mut budget = StreamBudget::new(self.inner.limits().max_stream_bytes());
        loop {
            let frame = tokio::select! {
                () = self.inner.close.cancelled() => {
                    self.remove_pending(correlation_id);
                    return Err(ClientError::Disconnected);
                }
                result = tokio::time::timeout_at(deadline, receiver.recv()) => match result {
                    Ok(Some(frame)) => frame,
                    Ok(None) => break,
                    Err(_) => {
                        self.remove_pending(correlation_id);
                        return Err(ClientError::Remote {
                            code: v1::ErrorCode::DeadlineExceeded,
                            message: "worker response deadline exceeded".to_owned(),
                        });
                    }
                },
            };
            if !matches!(
                &frame.payload,
                Some(v1::server_frame::Payload::StreamEnd(_) | v1::server_frame::Payload::Error(_))
            ) && budget
                .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
                .is_err()
            {
                self.remove_pending(correlation_id);
                self.inner.close.cancel();
                return Err(ClientError::Remote {
                    code: v1::ErrorCode::LimitExceeded,
                    message: "worker response stream exceeded its negotiated limit".to_owned(),
                });
            }
            match frame.payload {
                Some(v1::server_frame::Payload::StreamEnd(_)) => {
                    self.remove_pending(correlation_id);
                    pending_request.completed();
                    return Ok(payloads);
                }
                Some(v1::server_frame::Payload::Error(error)) => {
                    self.remove_pending(correlation_id);
                    pending_request.completed();
                    return Err(map_remote_error(error));
                }
                Some(payload) => payloads.push(payload),
                None => {}
            }
        }

        self.remove_pending(correlation_id);
        Err(ClientError::Disconnected)
    }

    fn remove_pending(&self, correlation_id: u64) {
        self.inner
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&correlation_id);
    }
}

fn deadline_after(duration: Duration) -> tokio::time::Instant {
    let now = tokio::time::Instant::now();
    now.checked_add(duration).unwrap_or(now)
}

fn spawn_best_effort_cancellation(inner: Arc<ClientInner>, cancellation: PendingCancellation) {
    if inner.close.is_cancelled() {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    drop(runtime.spawn(async move {
        let correlation_id = inner.next_id.fetch_add(1, Ordering::Relaxed);
        let frame = v1::ClientFrame {
            correlation_id,
            payload: Some(v1::client_frame::Payload::Cancel(v1::CancelRequest {
                session: Some(cancellation.session),
                request_id: cancellation.request_id,
            })),
        };
        let deadline = deadline_after(inner.limits().deadline(DeadlineKind::Request));
        let write = async {
            let mut writer = inner.writer.lock().await;
            write_frame(&mut *writer, &frame, inner.limits().max_message_bytes()).await
        };
        tokio::select! {
            () = inner.close.cancelled() => {}
            _ = tokio::time::timeout_at(deadline, write) => {}
        }
    }));
}

fn map_remote_error(error: v1::ProtocolError) -> ClientError {
    let code = v1::ErrorCode::try_from(error.code).unwrap_or(v1::ErrorCode::Internal);
    match code {
        v1::ErrorCode::Unauthenticated => ClientError::Unauthenticated,
        v1::ErrorCode::ClientUpdateRequired | v1::ErrorCode::WorkerUpdateRequired => {
            ClientError::Incompatible {
                code,
                message: error.message,
            }
        }
        _ => ClientError::Remote {
            code,
            message: error.message,
        },
    }
}

fn all_capabilities() -> Vec<i32> {
    [
        v1::Capability::Ingestion,
        v1::Capability::Query,
        v1::Capability::Events,
        v1::Capability::Cancellation,
        v1::Capability::GracefulShutdown,
        v1::Capability::KnowledgeSearch,
        v1::Capability::CorpusThemes,
        v1::Capability::TextEmbeddings,
        v1::Capability::PhotoVectors,
    ]
    .into_iter()
    .map(i32::from)
    .collect()
}

struct TextEmbeddingBackend {
    model: String,
    queries: Arc<dyn ingestion::EmbeddingProvider>,
    passages: Arc<dyn ingestion::EmbeddingProvider>,
}

impl TextEmbeddingBackend {
    fn embed(
        &self,
        request: v1::TextEmbeddingRequest,
        cancellation: &CancellationToken,
    ) -> Result<v1::TextEmbeddingResponse, v1::ProtocolError> {
        if request.inputs.len() > 32
            || request
                .inputs
                .iter()
                .any(|text| text.is_empty() || text.len() > 8192)
        {
            return Err(protocol_error(
                v1::ErrorCode::LimitExceeded,
                "text embedding batch exceeds its limits",
            ));
        }
        if !request.inputs.is_empty() && request.expected_model != self.model {
            return Err(protocol_error(
                v1::ErrorCode::InvalidRequest,
                "the active embedding model changed",
            ));
        }
        let provider = if request.query {
            &self.queries
        } else {
            &self.passages
        };
        let vectors = if request.inputs.is_empty() {
            Vec::new()
        } else {
            provider.embed(&request.inputs, cancellation).map_err(|_| {
                if cancellation.is_cancelled() {
                    protocol_error(v1::ErrorCode::Cancelled, "text embedding cancelled")
                } else {
                    protocol_error(
                        v1::ErrorCode::Internal,
                        "the local model could not embed the text",
                    )
                }
            })?
        };
        Ok(v1::TextEmbeddingResponse {
            model: self.model.clone(),
            vectors: vectors
                .into_iter()
                .map(|values| v1::TextEmbeddingVector { values })
                .collect(),
        })
    }
}

struct RuntimeState {
    text_embedding_backend: Option<Arc<TextEmbeddingBackend>>,
    photo_backend: Option<Arc<dyn photo_ipc::WorkerPhotoBackend>>,
    config: WorkerConfig,
    draining: AtomicBool,
    shutdown: CancellationToken,
    next_session: AtomicU64,
    next_job: AtomicU64,
    ingestion_backend: Option<Arc<dyn WorkerIngestionBackend>>,
    query_backend: Option<Arc<dyn WorkerQueryBackend>>,
    knowledge_backend: Option<Arc<dyn WorkerKnowledgeBackend>>,
    corpus_theme_backend: Option<Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>>,
    documents: Mutex<Vec<Arc<Document>>>,
    jobs: Mutex<Arc<HashMap<String, Arc<Job>>>>,
    connections: watch::Sender<usize>,
    authenticated_connections: AtomicUsize,
    session_gate: Mutex<()>,
    active_atomic: AtomicUsize,
    atomic_finished: Notify,
    concurrency: Arc<Semaphore>,
    pdf_spool_concurrency: Arc<Semaphore>,
}

#[derive(Clone)]
struct Document {
    tenant_id: String,
    library_id: String,
    document_id: String,
    metadata: BTreeMap<String, String>,
    content: Vec<u8>,
}

struct Job {
    tenant_id: String,
    library_id: String,
    document_id: String,
}

struct PendingIngestion {
    request_id: String,
    scope: v1::ResourceScope,
    start: v1::IngestionStart,
    content: PendingContent,
    budget: StreamBudget,
    digest: Option<Sha256>,
    next_sequence: u64,
    deadline: tokio::time::Instant,
    cancellation: CancellationToken,
    stream_finished: CancellationToken,
    _permit: OwnedSemaphorePermit,
    _pdf_spool_permit: Option<OwnedSemaphorePermit>,
}

enum PendingContent {
    Memory(Vec<u8>),
    PdfSpool(tokio::fs::File),
}

struct ConnectionState {
    ingestions: AsyncMutex<HashMap<u64, PendingIngestion>>,
    cancellations: Mutex<HashMap<String, CancellationToken>>,
    session: Mutex<Option<AuthenticatedSession>>,
    negotiated: AtomicBool,
    authenticated: AtomicBool,
    disconnected: CancellationToken,
}

struct AuthenticatedSession {
    session_id: String,
    token: Vec<u8>,
    expires_at: Option<tokio::time::Instant>,
}

struct PendingIngestionExpiration {
    correlation_id: u64,
    request_id: String,
    deadline: tokio::time::Instant,
    cancellation: CancellationToken,
    stream_finished: CancellationToken,
    state: Arc<RuntimeState>,
    connection: Arc<ConnectionState>,
    writer: Arc<ConnectionWriter>,
}

enum StreamPreparationError {
    Cancelled,
    Deadline,
    Limit(LimitError),
    Backend,
}

/// Cancellation ownership of one cancellable request, decided on the
/// connection read loop before the handler is spawned.
enum RequestRegistration {
    Unregistered,
    Registered(CancellationToken),
    Duplicate,
}

struct RequestRegistrationGuard {
    connection: Arc<ConnectionState>,
    request_id: String,
}

/// Deterministic encoded-byte budget for one knowledge response payload.
///
/// The negotiated maximum applies to the whole server frame, so the payload
/// budget subtracts a fixed allowance for the frame envelope (correlation id,
/// payload tag, and length prefix). Reserving a constant keeps the budget
/// deterministic and independent of the response contents.
const fn knowledge_response_budget(limits: ProtocolLimits) -> usize {
    const FRAME_ENVELOPE_BYTES: usize = 64;
    limits
        .max_message_bytes()
        .saturating_sub(FRAME_ENVELOPE_BYTES)
}

/// Maps a typed retrieval failure onto a sanitized protocol error.
fn knowledge_retrieval_error(
    error: &knowledge_retrieval::KnowledgeRetrievalError,
) -> v1::ProtocolError {
    use knowledge_retrieval::KnowledgeRetrievalError as RetrievalError;
    match error {
        RetrievalError::Cancelled => {
            protocol_error(v1::ErrorCode::Cancelled, "knowledge retrieval cancelled")
        }
        RetrievalError::EmptyQuery
        | RetrievalError::TooManyQueries { .. }
        | RetrievalError::InvalidPolicy => {
            protocol_error(v1::ErrorCode::InvalidRequest, error.to_string())
        }
        RetrievalError::UnboundedSourceRestriction { .. } => {
            protocol_error(v1::ErrorCode::LimitExceeded, error.to_string())
        }
        RetrievalError::SemanticUnavailable
        | RetrievalError::FullTextUnavailable
        | RetrievalError::RetrievalUnavailable => {
            protocol_error(v1::ErrorCode::Unavailable, error.to_string())
        }
        _ => protocol_error(v1::ErrorCode::Internal, "knowledge retrieval failed"),
    }
}

impl Drop for RequestRegistrationGuard {
    fn drop(&mut self) {
        self.connection
            .cancellations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.request_id);
    }
}

/// Isolated worker serving only platform-local IPC.
pub struct WorkerServer {
    state: Arc<RuntimeState>,
}

impl WorkerServer {
    /// Creates a worker using the deterministic in-memory fake engine.
    #[must_use]
    pub fn new(config: WorkerConfig) -> Self {
        Self::with_optional_backends(config, None, None)
    }

    /// Creates a worker backed by the durable ingestion pipeline.
    #[must_use]
    pub fn with_ingestion_backend(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
    ) -> Self {
        Self::with_optional_backends(config, Some(ingestion_backend), None)
    }

    /// Creates a worker backed by dense retrieval while retaining fake
    /// ingestion, primarily for independently testing query deployments.
    #[must_use]
    pub fn with_query_backend(
        config: WorkerConfig,
        query_backend: Arc<dyn WorkerQueryBackend>,
    ) -> Self {
        Self::with_optional_backends(config, None, Some(query_backend))
    }

    /// Creates a worker backed by durable ingestion and dense retrieval.
    #[must_use]
    pub fn with_backends(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
        query_backend: Arc<dyn WorkerQueryBackend>,
    ) -> Self {
        Self::with_optional_backends(config, Some(ingestion_backend), Some(query_backend))
    }

    /// Creates a worker backed by durable ingestion, dense retrieval, and
    /// bounded hybrid knowledge retrieval.
    #[must_use]
    pub fn with_all_backends(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
        query_backend: Arc<dyn WorkerQueryBackend>,
        knowledge_backend: Arc<dyn WorkerKnowledgeBackend>,
    ) -> Self {
        Self::compose(
            config,
            Some(ingestion_backend),
            Some(query_backend),
            Some(knowledge_backend),
            None,
        )
    }

    /// Creates a worker backed by durable ingestion, dense retrieval, hybrid
    /// knowledge retrieval, and corpus themes.
    #[must_use]
    pub fn with_all_backends_and_themes(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
        query_backend: Arc<dyn WorkerQueryBackend>,
        knowledge_backend: Arc<dyn WorkerKnowledgeBackend>,
        corpus_theme_backend: Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>,
    ) -> Self {
        Self::compose(
            config,
            Some(ingestion_backend),
            Some(query_backend),
            Some(knowledge_backend),
            Some(corpus_theme_backend),
        )
    }

    /// Creates a worker backed by knowledge retrieval only, primarily for
    /// independently testing search deployments.
    #[must_use]
    pub fn with_knowledge_backend(
        config: WorkerConfig,
        knowledge_backend: Arc<dyn WorkerKnowledgeBackend>,
    ) -> Self {
        Self::compose(config, None, None, Some(knowledge_backend), None)
    }

    /// Creates a worker backed by corpus themes only, primarily for
    /// independently testing the theme route.
    #[must_use]
    pub fn with_corpus_theme_backend(
        config: WorkerConfig,
        corpus_theme_backend: Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>,
    ) -> Self {
        Self::compose(config, None, None, None, Some(corpus_theme_backend))
    }

    fn with_optional_backends(
        config: WorkerConfig,
        ingestion_backend: Option<Arc<dyn WorkerIngestionBackend>>,
        query_backend: Option<Arc<dyn WorkerQueryBackend>>,
    ) -> Self {
        Self::compose(config, ingestion_backend, query_backend, None, None)
    }

    fn compose(
        config: WorkerConfig,
        ingestion_backend: Option<Arc<dyn WorkerIngestionBackend>>,
        query_backend: Option<Arc<dyn WorkerQueryBackend>>,
        knowledge_backend: Option<Arc<dyn WorkerKnowledgeBackend>>,
        corpus_theme_backend: Option<Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>>,
    ) -> Self {
        let concurrency = Arc::new(Semaphore::new(config.limits.max_concurrent_requests()));
        let (connections, _) = watch::channel(0);
        Self {
            state: Arc::new(RuntimeState {
                text_embedding_backend: None,
                photo_backend: None,
                config,
                draining: AtomicBool::new(false),
                shutdown: CancellationToken::new(),
                next_session: AtomicU64::new(1),
                next_job: AtomicU64::new(1),
                ingestion_backend,
                query_backend,
                knowledge_backend,
                corpus_theme_backend,
                documents: Mutex::new(Vec::new()),
                jobs: Mutex::new(Arc::new(HashMap::new())),
                connections,
                authenticated_connections: AtomicUsize::new(0),
                session_gate: Mutex::new(()),
                active_atomic: AtomicUsize::new(0),
                atomic_finished: Notify::new(),
                concurrency,
                pdf_spool_concurrency: Arc::new(Semaphore::new(1)),
            }),
        }
    }

    #[cfg(any(test, feature = "semantic-runtime"))]
    fn with_text_embeddings(
        mut self,
        preprocessing: &str,
        queries: Arc<dyn ingestion::EmbeddingProvider>,
        passages: Arc<dyn ingestion::EmbeddingProvider>,
    ) -> Self {
        let fingerprint = format!(
            "text-embeddings/1
{preprocessing}
{:?}
{:?}",
            queries.identity(),
            passages.identity()
        );
        Arc::get_mut(&mut self.state)
            .expect("unshared worker during construction")
            .text_embedding_backend = Some(Arc::new(TextEmbeddingBackend {
            model: blake3::hash(fingerprint.as_bytes()).to_hex().to_string(),
            queries,
            passages,
        }));
        self
    }

    /// Serves photo-vector operations (task 0425) from `backend`.
    #[must_use]
    pub fn with_photo_vectors(mut self, backend: Arc<dyn photo_ipc::WorkerPhotoBackend>) -> Self {
        Arc::get_mut(&mut self.state)
            .expect("unshared worker during construction")
            .photo_backend = Some(backend);
        self
    }

    /// Binds the local endpoint and serves until graceful or idle shutdown.
    ///
    /// # Errors
    ///
    /// Returns a typed endpoint, permission, or transport failure.
    pub async fn run(self) -> Result<(), ServerError> {
        run_local(self.state).await
    }
}

async fn serve_connection(stream: BoxedIo, state: Arc<RuntimeState>) -> Result<(), ServerError> {
    struct ConnectionGuard {
        state: Arc<RuntimeState>,
        connection: Arc<ConnectionState>,
    }
    impl Drop for ConnectionGuard {
        fn drop(&mut self) {
            let _session_gate = self
                .state
                .session_gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cancel_connection_work(&self.connection);
            if self
                .connection
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
                .is_some()
            {
                self.state
                    .authenticated_connections
                    .fetch_sub(1, Ordering::AcqRel);
            }
            self.state
                .connections
                .send_modify(|count| *count = count.saturating_sub(1));
        }
    }

    let (mut reader, writer) = tokio::io::split(stream);
    let connection = Arc::new(ConnectionState {
        ingestions: AsyncMutex::new(HashMap::new()),
        cancellations: Mutex::new(HashMap::new()),
        session: Mutex::new(None),
        negotiated: AtomicBool::new(false),
        authenticated: AtomicBool::new(false),
        disconnected: CancellationToken::new(),
    });
    let writer = Arc::new(ConnectionWriter {
        transport: AsyncMutex::new(writer),
        disconnected: connection.disconnected.clone(),
    });
    let _guard = ConnectionGuard {
        state: Arc::clone(&state),
        connection: Arc::clone(&connection),
    };
    let handshake_deadline = deadline_after(
        state
            .config
            .limits
            .deadline(fm_semantic_protocol::DeadlineKind::Request),
    );
    loop {
        let read =
            read_frame::<_, v1::ClientFrame>(&mut reader, state.config.limits.max_message_bytes());
        let result = tokio::select! {
            () = state.shutdown.cancelled() => return Ok(()),
            () = connection.disconnected.cancelled() => return Ok(()),
            result = async {
                if connection.authenticated.load(Ordering::Acquire) {
                    tokio::time::timeout(
                        state
                            .config
                            .limits
                            .deadline(fm_semantic_protocol::DeadlineKind::Stream),
                        read,
                    )
                    .await
                } else {
                    tokio::time::timeout_at(handshake_deadline, read).await
                }
            } => result,
        };
        let frame = match result {
            Err(_) => {
                cancel_connection_work(&connection);
                return Ok(());
            }
            Ok(Ok(frame)) => frame,
            Ok(Err(FrameError::Io(error)))
                if matches!(
                    error.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::BrokenPipe
                ) =>
            {
                cancel_connection_work(&connection);
                return Ok(());
            }
            Ok(Err(error)) => return Err(error.into()),
        };
        let connection_state = Arc::clone(&state);
        let request_connection = Arc::clone(&connection);
        let connection_writer = Arc::clone(&writer);
        if matches!(
            &frame.payload,
            Some(
                v1::client_frame::Payload::Ingestion(_)
                    | v1::client_frame::Payload::Cancel(_)
                    | v1::client_frame::Payload::Shutdown(_)
            )
        ) || matches!(
            &frame.payload,
            Some(v1::client_frame::Payload::Query(_))
                if state.draining.load(Ordering::Acquire)
        ) {
            handle_frame(
                frame,
                connection_state,
                request_connection,
                connection_writer,
                None,
                RequestRegistration::Unregistered,
            )
            .await;
        } else {
            let Ok(permit) = Arc::clone(&state.concurrency).try_acquire_owned() else {
                send_error(
                    &writer,
                    frame.correlation_id,
                    protocol_error(
                        v1::ErrorCode::LimitExceeded,
                        "concurrent request limit reached",
                    ),
                    state.config.limits,
                )
                .await;
                continue;
            };
            let request_registration = match &frame.payload {
                Some(v1::client_frame::Payload::Query(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !state.draining.load(Ordering::Acquire)
                        && !connection.disconnected.is_cancelled()
                        && validate_query(request).is_ok() =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                // Knowledge retrieval registers its cancellation on the read
                // loop, exactly like an ordinary query: a cancel frame that
                // arrives immediately after the search frame is then always
                // observed by the running search instead of racing the spawned
                // handler task.
                Some(v1::client_frame::Payload::KnowledgeSearch(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !connection.disconnected.is_cancelled()
                        && validate_knowledge_search(request).is_ok() =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                Some(v1::client_frame::Payload::CorpusThemes(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !connection.disconnected.is_cancelled()
                        && !request.request_id.is_empty() =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                Some(v1::client_frame::Payload::TextEmbeddings(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !connection.disconnected.is_cancelled()
                        && !request.request_id.is_empty()
                        && request.request_id.len() <= 128 =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                Some(v1::client_frame::Payload::PhotoVectors(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !connection.disconnected.is_cancelled()
                        && !request.request_id.is_empty()
                        && request.request_id.len() <= 128 =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                _ => RequestRegistration::Unregistered,
            };
            let handshake = matches!(
                &frame.payload,
                Some(
                    v1::client_frame::Payload::Negotiate(_)
                        | v1::client_frame::Payload::OpenSession(_)
                )
            );
            let handle = async move {
                handle_frame(
                    frame,
                    connection_state,
                    request_connection,
                    connection_writer,
                    Some(permit),
                    request_registration,
                )
                .await;
            };
            if handshake {
                // Release the permit before reading the next handshake frame.
                handle.await;
            } else {
                tokio::spawn(handle);
            }
        }
    }
}

async fn run_text_embeddings(
    request: v1::TextEmbeddingRequest,
    state: &RuntimeState,
    connection: &Arc<ConnectionState>,
    registration: RequestRegistration,
) -> Result<v1::TextEmbeddingResponse, v1::ProtocolError> {
    if !session_matches(connection, request.session.as_ref()) {
        return Err(protocol_error(
            v1::ErrorCode::Unauthenticated,
            "session rejected",
        ));
    }
    let RequestRegistration::Registered(cancellation) = registration else {
        return Err(protocol_error(
            v1::ErrorCode::InvalidRequest,
            "request identifier is missing or already active",
        ));
    };
    let _registration = RequestRegistrationGuard {
        connection: Arc::clone(connection),
        request_id: request.request_id.clone(),
    };
    if state.draining.load(Ordering::Acquire) {
        return Err(protocol_error(
            v1::ErrorCode::Unavailable,
            "semantic worker is draining",
        ));
    }
    let backend = state.text_embedding_backend.clone().ok_or_else(|| {
        protocol_error(
            v1::ErrorCode::Unavailable,
            "text embeddings are unavailable",
        )
    })?;
    if request.inputs.is_empty() {
        return backend.embed(request, &cancellation);
    }
    let _cancel_on_exit = cancellation.clone().drop_guard();
    let task_cancellation = cancellation.clone();
    let task = tokio::task::spawn_blocking(move || backend.embed(request, &task_cancellation));
    tokio::select! {
        () = connection.disconnected.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "text embedding cancelled")),
        () = cancellation.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "text embedding cancelled")),
        result = tokio::time::timeout(state.config.limits.deadline(DeadlineKind::Request), task) => match result {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(protocol_error(v1::ErrorCode::Internal, "text embedding failed")),
            Err(_) => Err(protocol_error(v1::ErrorCode::DeadlineExceeded, "text embedding deadline exceeded")),
        },
    }
}

async fn run_photo_vectors(
    request: v1::PhotoVectorRequest,
    state: &RuntimeState,
    connection: &Arc<ConnectionState>,
    registration: RequestRegistration,
) -> Result<v1::PhotoVectorResponse, v1::ProtocolError> {
    if !session_matches(connection, request.session.as_ref()) {
        return Err(protocol_error(
            v1::ErrorCode::Unauthenticated,
            "session rejected",
        ));
    }
    let RequestRegistration::Registered(cancellation) = registration else {
        return Err(protocol_error(
            v1::ErrorCode::InvalidRequest,
            "request identifier is missing or already active",
        ));
    };
    let _registration = RequestRegistrationGuard {
        connection: Arc::clone(connection),
        request_id: request.request_id.clone(),
    };
    if state.draining.load(Ordering::Acquire) {
        return Err(protocol_error(
            v1::ErrorCode::Unavailable,
            "semantic worker is draining",
        ));
    }
    let backend = state.photo_backend.clone().ok_or_else(|| {
        protocol_error(v1::ErrorCode::Unavailable, "photo vectors are unavailable")
    })?;
    let (Some(scope), Some(operation)) = (request.scope, request.operation) else {
        return Err(protocol_error(
            v1::ErrorCode::InvalidRequest,
            "photo request needs a scope and an operation",
        ));
    };
    let _cancel_on_exit = cancellation.clone().drop_guard();
    let task_cancellation = cancellation.clone();
    let task =
        tokio::task::spawn_blocking(move || backend.execute(&scope, operation, &task_cancellation));
    tokio::select! {
        () = connection.disconnected.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "photo operation cancelled")),
        () = cancellation.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "photo operation cancelled")),
        result = tokio::time::timeout(state.config.limits.deadline(DeadlineKind::Request), task) => match result {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(protocol_error(v1::ErrorCode::Internal, "photo operation failed")),
            Err(_) => Err(protocol_error(v1::ErrorCode::DeadlineExceeded, "photo operation deadline exceeded")),
        },
    }
}

async fn handle_frame(
    frame: v1::ClientFrame,
    state: Arc<RuntimeState>,
    connection: Arc<ConnectionState>,
    writer: Arc<ConnectionWriter>,
    request_permit: Option<OwnedSemaphorePermit>,
    request_registration: RequestRegistration,
) {
    let mut request_permit = request_permit;
    let correlation_id = frame.correlation_id;
    let payload = match frame.payload {
        Some(v1::client_frame::Payload::Negotiate(request)) => {
            // Knowledge retrieval is advertised only when this worker actually
            // composes a knowledge backend, so a client can distinguish "this
            // build cannot search knowledge" from "this search found nothing".
            let mut capabilities = vec![
                v1::Capability::Ingestion,
                v1::Capability::Query,
                v1::Capability::Events,
                v1::Capability::Cancellation,
                v1::Capability::GracefulShutdown,
            ];
            if state.knowledge_backend.is_some() {
                capabilities.push(v1::Capability::KnowledgeSearch);
            }
            if state.text_embedding_backend.is_some() {
                capabilities.push(v1::Capability::TextEmbeddings);
            }
            if state.corpus_theme_backend.is_some() {
                capabilities.push(v1::Capability::CorpusThemes);
            }
            if state.photo_backend.is_some() {
                capabilities.push(v1::Capability::PhotoVectors);
            }
            match Negotiator::new(state.config.versions, capabilities, state.config.limits)
                .negotiate(&request)
            {
                Ok(response) => {
                    connection.negotiated.store(true, Ordering::Release);
                    v1::server_frame::Payload::Negotiated(response)
                }
                Err(error) => {
                    send_error(
                        &writer,
                        correlation_id,
                        negotiation_error(error),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::OpenSession(request)) => {
            if !connection.negotiated.load(Ordering::Acquire) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::InvalidRequest,
                        "protocol negotiation is required",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            }
            if !secret_matches(&state.config.secret, &request.authentication_token) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "authentication rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let session_gate = state
                .session_gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.draining.load(Ordering::Acquire) || connection.disconnected.is_cancelled() {
                drop(session_gate);
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "worker is draining"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let id = state.next_session.fetch_add(1, Ordering::Relaxed);
            let session_id = format!("session-{id}");
            let token = LaunchSecret::generate().as_bytes().to_vec();
            let expires_at = state
                .config
                .session_lifetime
                .and_then(|lifetime| tokio::time::Instant::now().checked_add(lifetime));
            let mut session = connection
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if session.is_none() {
                state
                    .authenticated_connections
                    .fetch_add(1, Ordering::AcqRel);
            }
            *session = Some(AuthenticatedSession {
                session_id: session_id.clone(),
                token: token.clone(),
                expires_at,
            });
            drop(session);
            connection.authenticated.store(true, Ordering::Release);
            drop(session_gate);
            v1::server_frame::Payload::SessionOpened(v1::OpenSessionResponse {
                session_id,
                session_token: token,
                expires_at_unix_ms: state.config.session_lifetime.map_or(0, |lifetime| {
                    now_millis()
                        .saturating_add(u64::try_from(lifetime.as_millis()).unwrap_or(u64::MAX))
                }),
            })
        }
        Some(v1::client_frame::Payload::Health(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            v1::server_frame::Payload::Health(v1::HealthResponse {
                status: if state.draining.load(Ordering::Acquire) {
                    v1::HealthStatus::Draining.into()
                } else {
                    v1::HealthStatus::Serving.into()
                },
                detail: String::new(),
                protocol_version: 1,
                active_requests: u32::try_from(
                    state.config.limits.max_concurrent_requests()
                        - state.concurrency.available_permits(),
                )
                .unwrap_or(u32::MAX),
            })
        }
        Some(v1::client_frame::Payload::Shutdown(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let session_gate = state
                .session_gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let connected_clients = state.authenticated_connections.load(Ordering::Acquire);
            if connected_clients > 1 {
                drop(session_gate);
                send_payload(
                    &writer,
                    correlation_id,
                    v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse {
                        draining: false,
                        remaining_clients: u32::try_from(connected_clients - 1).unwrap_or(u32::MAX),
                    }),
                    state.config.limits,
                )
                .await;
                return;
            }
            state.draining.store(true, Ordering::Release);
            drop(session_gate);
            let payload = v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse {
                draining: true,
                remaining_clients: 0,
            });
            send_payload(&writer, correlation_id, payload, state.config.limits).await;
            let requested = Duration::from_millis(request.grace_period_ms);
            let grace = requested.min(
                state
                    .config
                    .limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Shutdown),
            );
            tokio::spawn(async move {
                let wait_for_atomic = async {
                    loop {
                        let finished = state.atomic_finished.notified();
                        if state.active_atomic.load(Ordering::Acquire) == 0 {
                            break;
                        }
                        finished.await;
                    }
                };
                let _ = tokio::time::timeout(grace, wait_for_atomic).await;
                state.shutdown.cancel();
            });
            return;
        }
        Some(v1::client_frame::Payload::Ingestion(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if state.draining.load(Ordering::Acquire) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "worker is draining"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if let Err(error) = validate_ingestion_with_limits(&request, state.config.limits) {
                if matches!(
                    &request.payload,
                    Some(v1::ingestion_request::Payload::Chunk(_))
                ) {
                    let pending = connection.ingestions.lock().await.remove(&correlation_id);
                    discard_pending_ingestion(&connection, pending.as_ref());
                }
                send_error(
                    &writer,
                    correlation_id,
                    request_validation_error(error),
                    state.config.limits,
                )
                .await;
                return;
            }
            match request.payload {
                Some(v1::ingestion_request::Payload::Start(start)) => {
                    if connection
                        .ingestions
                        .lock()
                        .await
                        .contains_key(&correlation_id)
                    {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion already started",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    let Some(scope) = request.scope else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    if start.expected_content_bytes
                        > state.config.limits.max_ingestion_bytes(&start.media_type)
                    {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::LimitExceeded,
                                "declared content exceeds stream limit",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    if start.pdf_images_consented && start.media_type != "application/pdf" {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "PDF image consent requires PDF content",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    let Ok(permit) = Arc::clone(&state.concurrency).try_acquire_owned() else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::LimitExceeded,
                                "concurrent request limit reached",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    let (content, pdf_spool_permit) = if start.expected_content_bytes
                        > state.config.limits.max_stream_bytes()
                        || (cfg!(feature = "experimental-pdf-render")
                            && start.media_type == "application/pdf"
                            && start.pdf_images_consented)
                    {
                        let Ok(spool_permit) =
                            Arc::clone(&state.pdf_spool_concurrency).try_acquire_owned()
                        else {
                            send_error(
                                &writer,
                                correlation_id,
                                protocol_error(
                                    v1::ErrorCode::LimitExceeded,
                                    "PDF spool is occupied",
                                ),
                                state.config.limits,
                            )
                            .await;
                            return;
                        };
                        let file = match tempfile::tempfile() {
                            Ok(file) => file,
                            Err(error) => {
                                send_error(
                                    &writer,
                                    correlation_id,
                                    protocol_error(
                                        v1::ErrorCode::Internal,
                                        format!("PDF spool creation failed: {error}"),
                                    ),
                                    state.config.limits,
                                )
                                .await;
                                return;
                            }
                        };
                        (
                            PendingContent::PdfSpool(tokio::fs::File::from_std(file)),
                            Some(spool_permit),
                        )
                    } else {
                        (PendingContent::Memory(Vec::new()), None)
                    };
                    let Some(cancellation) =
                        register_cancellation(&connection, &request.request_id)
                    else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "request identifier is already active",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    let stream_finished = CancellationToken::new();
                    let request_id = request.request_id;
                    let ingestion_timeout = state.config.effective_ingestion_timeout();
                    let deadline = deadline_after(ingestion_timeout);
                    let budget = StreamBudget::new(
                        state.config.limits.max_ingestion_bytes(&start.media_type),
                    );
                    let digest = (!start.expected_sha256.is_empty()
                        || matches!(content, PendingContent::PdfSpool(_)))
                    .then(Sha256::new);
                    connection.ingestions.lock().await.insert(
                        correlation_id,
                        PendingIngestion {
                            request_id: request_id.clone(),
                            scope,
                            start,
                            content,
                            budget,
                            digest,
                            next_sequence: 0,
                            deadline,
                            cancellation: cancellation.clone(),
                            stream_finished: stream_finished.clone(),
                            _permit: permit,
                            _pdf_spool_permit: pdf_spool_permit,
                        },
                    );
                    tokio::spawn(expire_pending_ingestion(PendingIngestionExpiration {
                        correlation_id,
                        request_id,
                        deadline,
                        cancellation,
                        stream_finished,
                        state: Arc::clone(&state),
                        connection: Arc::clone(&connection),
                        writer: Arc::clone(&writer),
                    }));
                    return;
                }
                Some(v1::ingestion_request::Payload::Chunk(chunk)) => {
                    let mut ingestions = connection.ingestions.lock().await;
                    let Some(pending) = ingestions.get_mut(&correlation_id) else {
                        drop(ingestions);
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::InvalidRequest, "ingestion has no start"),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    if request.request_id != pending.request_id {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion request identifier changed",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    let scope_matches = request.scope.as_ref().is_some_and(|scope| {
                        scope.tenant_id == pending.scope.tenant_id
                            && scope.library_id == pending.scope.library_id
                    });
                    let next_sequence = pending.next_sequence.checked_add(1);
                    if !scope_matches
                        || chunk.sequence != pending.next_sequence
                        || next_sequence.is_none()
                    {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion chunk sequence or scope changed",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    if pending
                        .budget
                        .consume(u64::try_from(chunk.content.len()).unwrap_or(u64::MAX))
                        .is_err()
                    {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::LimitExceeded,
                                "ingestion stream limit exceeded",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    pending.next_sequence = next_sequence.unwrap_or(pending.next_sequence);
                    if let Some(digest) = &mut pending.digest {
                        digest.update(&chunk.content);
                    }
                    let write_result = match &mut pending.content {
                        PendingContent::Memory(content) => {
                            content.extend_from_slice(&chunk.content);
                            Ok(())
                        }
                        PendingContent::PdfSpool(file) => file.write_all(&chunk.content).await,
                    };
                    if let Err(error) = write_result {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::Internal,
                                format!("PDF spool write failed: {error}"),
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    if !chunk.end_of_stream {
                        return;
                    }
                    let Some(pending) = ingestions.remove(&correlation_id) else {
                        return;
                    };
                    pending.stream_finished.cancel();
                    drop(ingestions);
                    state.active_atomic.fetch_add(1, Ordering::AcqRel);
                    tokio::spawn(complete_ingestion(
                        pending,
                        correlation_id,
                        Arc::clone(&state),
                        Arc::clone(&connection),
                        Arc::clone(&writer),
                    ));
                    return;
                }
                None => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "ingestion payload is required",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::Query(request)) => {
            let mut registration_guard =
                matches!(&request_registration, RequestRegistration::Registered(_)).then(|| {
                    RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    }
                });
            let deadline = deadline_after(
                state
                    .config
                    .limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Stream),
            );
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if state.draining.load(Ordering::Acquire) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "worker is draining"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if let Err(error) = validate_query(&request) {
                send_error(
                    &writer,
                    correlation_id,
                    request_validation_error(error),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(scope) = request.scope else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                    state.config.limits,
                )
                .await;
                return;
            };
            if connection.disconnected.is_cancelled() {
                return;
            }
            let cancellation = match request_registration {
                RequestRegistration::Registered(cancellation) => cancellation,
                RequestRegistration::Duplicate => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "request identifier is already active",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                RequestRegistration::Unregistered => {
                    let Some(cancellation) =
                        register_cancellation(&connection, &request.request_id)
                    else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "request identifier is already active",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    registration_guard = Some(RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    });
                    cancellation
                }
            };
            let documents = state
                .documents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let query_backend = state.query_backend.clone();
            let query_text = request.query.clone();
            let intent = v1::QueryIntent::try_from(request.intent).expect("validated query intent");
            let concept_query = request.concept_query.map(|query| ConceptFolderQuery {
                vocabulary_id: query.vocabulary_id,
                concept_uris: query.concept_uris,
                root_id: query.root_id,
                workspace_id: query.workspace_id,
                include_unavailable: query.include_unavailable,
                offset: query.offset,
            });
            let maximum_results = request.maximum_results;
            let backend_scope = scope.clone();
            let scan_cancellation = cancellation.clone();
            let scan_disconnected = connection.disconnected.clone();
            let limits = state.config.limits;
            let test_scan_delay = state.config.test_query_scan_delay;
            let prepared = tokio::task::spawn_blocking(move || {
                if let Some(backend) = query_backend {
                    let results = backend
                        .query(
                            WorkerQueryInput {
                                tenant_id: backend_scope.tenant_id,
                                library_id: backend_scope.library_id,
                                query: query_text,
                                intent,
                                concept_query,
                                maximum_results,
                            },
                            &scan_cancellation,
                        )
                        .map_err(|_| StreamPreparationError::Backend)?;
                    return bounded_result_frames(
                        correlation_id,
                        results,
                        &scan_cancellation,
                        &scan_disconnected,
                        limits,
                        deadline,
                    );
                }
                bounded_query_frames(QueryScan {
                    documents,
                    correlation_id,
                    scope,
                    query: query_text,
                    maximum_results,
                    cancellation: scan_cancellation,
                    disconnected: scan_disconnected,
                    limits,
                    deadline,
                    test_scan_delay,
                })
            })
            .await;
            let preparation = match prepared {
                Ok(preparation) => preparation,
                Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "query execution failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            let frames = match preparation {
                Ok(frames) => frames,
                Err(StreamPreparationError::Cancelled) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(StreamPreparationError::Deadline) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::DeadlineExceeded,
                            "query stream deadline exceeded",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(StreamPreparationError::Limit(error)) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::LimitExceeded,
                            format!("query result {error}"),
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(StreamPreparationError::Backend) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "semantic query failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            send_query_results(
                &writer,
                correlation_id,
                frames,
                cancellation,
                state.config.limits,
                deadline,
                state.config.test_query_write_delay,
            )
            .await;
            drop(registration_guard);
            return;
        }
        Some(v1::client_frame::Payload::GetIngestionJob(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(scope) = request.scope else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                    state.config.limits,
                )
                .await;
                return;
            };
            if let Some(backend) = &state.ingestion_backend {
                let job = match backend.job(&scope.tenant_id, &scope.library_id, &request.job_id) {
                    Ok(Some(job)) => job,
                    Ok(None) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion job was not found",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    Err(error) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::Internal, error),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                };
                let state_value = match job.state {
                    IngestionState::Pending => v1::JobState::Pending,
                    IngestionState::Running => v1::JobState::Running,
                    IngestionState::Completed => v1::JobState::Completed,
                    IngestionState::Failed => v1::JobState::Failed,
                    IngestionState::Cancelled => v1::JobState::Cancelled,
                    IngestionState::Skipped => v1::JobState::Skipped,
                };
                let payload = v1::server_frame::Payload::IngestionJob(v1::IngestionJob {
                    job_id: request.job_id.clone(),
                    document_id: job.document_id,
                    state: state_value.into(),
                    progress: Some(v1::Progress {
                        operation_id: request.job_id,
                        phase: job.phase,
                        completed_units: job.completed,
                        total_units: job.total,
                    }),
                    error: job
                        .error
                        .map(|error| protocol_error(v1::ErrorCode::Internal, error)),
                    coverage_detail: job.coverage_detail,
                });
                send_payload_until(
                    &writer,
                    correlation_id,
                    payload,
                    state.config.limits,
                    deadline_after(
                        state
                            .config
                            .limits
                            .deadline(fm_semantic_protocol::DeadlineKind::Request),
                    ),
                    None,
                )
                .await;
                return;
            }
            let job = state
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&request.job_id)
                .filter(|job| {
                    job.tenant_id == scope.tenant_id && job.library_id == scope.library_id
                })
                .map(|job| (job.document_id.clone(), request.job_id.clone()));
            let Some((document_id, job_id)) = job else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "ingestion job was not found"),
                    state.config.limits,
                )
                .await;
                return;
            };
            v1::server_frame::Payload::IngestionJob(v1::IngestionJob {
                job_id: job_id.clone(),
                document_id,
                state: v1::JobState::Completed.into(),
                progress: Some(v1::Progress {
                    operation_id: job_id,
                    phase: "completed".to_owned(),
                    completed_units: 1,
                    total_units: 1,
                }),
                error: None,
                coverage_detail: None,
            })
        }
        Some(v1::client_frame::Payload::Events(request)) => {
            let deadline = deadline_after(
                state
                    .config
                    .limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Stream),
            );
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(scope) = request.scope else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                    state.config.limits,
                )
                .await;
                return;
            };
            let jobs = Arc::clone(
                &state
                    .jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            let event_scan = EventScan {
                jobs,
                correlation_id,
                scope,
                disconnected: connection.disconnected.clone(),
                limits: state.config.limits,
                deadline,
                test_scan_delay: state.config.test_event_scan_delay,
                test_phase_bytes: state.config.test_event_phase_bytes,
            };
            let preparation = tokio::time::timeout_at(
                deadline,
                tokio::task::spawn_blocking(move || bounded_event_frames(event_scan)),
            )
            .await;
            let frames = match preparation {
                Ok(Ok(Ok(frames))) => frames,
                Ok(Ok(Err(StreamPreparationError::Cancelled))) => return,
                Ok(Ok(Err(StreamPreparationError::Deadline))) | Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::DeadlineExceeded,
                            "event stream deadline exceeded",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Ok(Ok(Err(StreamPreparationError::Limit(error)))) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::LimitExceeded, format!("event {error}")),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Ok(Ok(Err(StreamPreparationError::Backend))) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "event snapshot failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Ok(Err(_)) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "event snapshot failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            send_event_snapshot(
                &writer,
                correlation_id,
                frames,
                state.config.limits,
                deadline,
            )
            .await;
            return;
        }
        Some(v1::client_frame::Payload::TextEmbeddings(request)) => {
            let result =
                run_text_embeddings(request, &state, &connection, request_registration).await;
            match result {
                Ok(response) => v1::server_frame::Payload::TextEmbeddings(response),
                Err(error) => {
                    send_error(&writer, correlation_id, error, state.config.limits).await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::PhotoVectors(request)) => {
            let result =
                run_photo_vectors(request, &state, &connection, request_registration).await;
            match result {
                Ok(response) => v1::server_frame::Payload::PhotoVectors(response),
                Err(error) => {
                    send_error(&writer, correlation_id, error, state.config.limits).await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::KnowledgeCapabilities(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let capabilities = state
                .knowledge_backend
                .as_ref()
                .map(|backend| backend.capabilities())
                .unwrap_or(knowledge_retrieval::KnowledgeCapabilities {
                    full_text: false,
                    query_embeddings: false,
                });
            v1::server_frame::Payload::KnowledgeCapabilities(v1::KnowledgeCapabilities {
                full_text: capabilities.full_text,
                query_embeddings: capabilities.query_embeddings,
            })
        }
        Some(v1::client_frame::Payload::KnowledgeSearch(request)) => {
            let registration_guard =
                matches!(&request_registration, RequestRegistration::Registered(_)).then(|| {
                    RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    }
                });
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if let Err(error) = validate_knowledge_search(&request) {
                send_error(
                    &writer,
                    correlation_id,
                    request_validation_error(error),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(backend) = state.knowledge_backend.clone() else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::Unavailable,
                        "knowledge retrieval is unavailable",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            };
            let retrieval = match knowledge_ipc::request_from_wire(&request) {
                Ok(retrieval) => retrieval,
                Err(error) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::InvalidRequest, error.to_string()),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            let (cancellation, _registration_guard) = match request_registration {
                RequestRegistration::Registered(cancellation) => (cancellation, registration_guard),
                RequestRegistration::Duplicate => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "request identifier is already active",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                RequestRegistration::Unregistered => {
                    let Some(cancellation) =
                        register_cancellation(&connection, &request.request_id)
                    else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "request identifier is already active",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    (
                        cancellation,
                        Some(RequestRegistrationGuard {
                            connection: Arc::clone(&connection),
                            request_id: request.request_id.clone(),
                        }),
                    )
                }
            };
            if cancellation.is_cancelled() {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "knowledge retrieval cancelled"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let disconnected = connection.disconnected.clone();
            let search_cancellation = cancellation.clone();
            let executed = tokio::task::spawn_blocking(move || {
                backend.search(retrieval, &search_cancellation)
            });
            let result = tokio::select! {
                result = executed => result,
                () = disconnected.cancelled() => {
                    cancellation.cancel();
                    return;
                }
            };
            match result {
                Ok(Ok(retrieval)) => match knowledge_ipc::bounded_response_to_wire(
                    &retrieval,
                    knowledge_response_budget(state.config.limits),
                ) {
                    Ok(response) => v1::server_frame::Payload::KnowledgeResult(response),
                    Err(error @ knowledge_ipc::KnowledgeWireError::ResponseTooLarge { .. }) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::LimitExceeded, error.to_string()),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    Err(error) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::Internal, error.to_string()),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                },
                Ok(Err(error)) => {
                    send_error(
                        &writer,
                        correlation_id,
                        knowledge_retrieval_error(&error),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "knowledge retrieval failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::CorpusThemes(request)) => {
            let registration_guard =
                matches!(&request_registration, RequestRegistration::Registered(_)).then(|| {
                    RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    }
                });
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(backend) = state.corpus_theme_backend.clone() else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "corpus themes are unavailable"),
                    state.config.limits,
                )
                .await;
                return;
            };
            let Ok(theme_request) = corpus_theme_ipc::decode_request(&request.payload) else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::InvalidRequest,
                        "corpus theme request is malformed",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            };
            let (cancellation, _registration_guard) = match request_registration {
                RequestRegistration::Registered(cancellation) => (cancellation, registration_guard),
                RequestRegistration::Duplicate | RequestRegistration::Unregistered => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "request identifier is missing or already active",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            if cancellation.is_cancelled() {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "corpus theme operation cancelled"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let disconnected = connection.disconnected.clone();
            let task_cancellation = cancellation.clone();
            let executed = tokio::task::spawn_blocking(move || {
                backend.handle(theme_request, &task_cancellation)
            });
            let result = tokio::select! {
                result = executed => result,
                () = disconnected.cancelled() => {
                    cancellation.cancel();
                    return;
                }
            };
            let response = match result {
                Ok(Ok(response)) => response,
                Ok(Err(error)) => match corpus_theme_ipc::failure_of(error) {
                    Ok(failure) => corpus_theme_ipc::ThemeResponse::Failure(failure),
                    Err(_) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::Cancelled,
                                "corpus theme operation cancelled",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                },
                Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "corpus theme operation failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            match corpus_theme_ipc::encode_response_bounded(
                response,
                knowledge_response_budget(state.config.limits),
            ) {
                Ok(payload) => {
                    v1::server_frame::Payload::CorpusThemes(v1::CorpusThemesResponse { payload })
                }
                Err(error) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::LimitExceeded, error.to_string()),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::Cancel(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let cancellation = connection
                .cancellations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&request.request_id)
                .cloned();
            let accepted = cancellation.is_some();
            if let Some(cancellation) = cancellation {
                cancellation.cancel();
            }
            send_payload(
                &writer,
                correlation_id,
                v1::server_frame::Payload::Cancelled(v1::CancelResponse { accepted }),
                state.config.limits,
            )
            .await;
            return;
        }
        None => {
            send_error(
                &writer,
                correlation_id,
                protocol_error(v1::ErrorCode::InvalidRequest, "unsupported request"),
                state.config.limits,
            )
            .await;
            return;
        }
    };
    if matches!(
        payload,
        v1::server_frame::Payload::Negotiated(_) | v1::server_frame::Payload::SessionOpened(_)
    ) {
        // A client may start its next handshake the moment it reads this
        // reply, so the slot must already be free by then.
        drop(request_permit.take());
    }
    send_payload(&writer, correlation_id, payload, state.config.limits).await;
    drop(request_permit);
}

fn cancel_connection_work(connection: &ConnectionState) {
    connection.disconnected.cancel();
    connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain()
        .for_each(|(_, token)| token.cancel());
}

fn register_cancellation(
    connection: &ConnectionState,
    request_id: &str,
) -> Option<CancellationToken> {
    let mut cancellations = connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cancellations.contains_key(request_id) {
        return None;
    }
    let cancellation = CancellationToken::new();
    cancellations.insert(request_id.to_owned(), cancellation.clone());
    Some(cancellation)
}

fn discard_pending_ingestion(connection: &ConnectionState, pending: Option<&PendingIngestion>) {
    let Some(pending) = pending else {
        return;
    };
    pending.stream_finished.cancel();
    connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&pending.request_id);
}

async fn expire_pending_ingestion(expiration: PendingIngestionExpiration) {
    let PendingIngestionExpiration {
        correlation_id,
        request_id,
        deadline,
        cancellation,
        stream_finished,
        state,
        connection,
        writer,
    } = expiration;
    enum Expiration {
        Cancelled,
        Deadline,
    }

    let expiration = tokio::select! {
        biased;
        () = connection.disconnected.cancelled() => return,
        () = stream_finished.cancelled() => return,
        () = cancellation.cancelled() => Expiration::Cancelled,
        () = tokio::time::sleep_until(deadline) => Expiration::Deadline,
    };
    let removed = {
        let mut ingestions = connection.ingestions.lock().await;
        if ingestions
            .get(&correlation_id)
            .is_some_and(|pending| pending.request_id == request_id)
        {
            ingestions.remove(&correlation_id)
        } else {
            None
        }
    };
    if removed.is_none() {
        return;
    }
    connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&request_id);
    let (code, message) = match expiration {
        Expiration::Cancelled => (v1::ErrorCode::Cancelled, "ingestion cancelled"),
        Expiration::Deadline => (
            v1::ErrorCode::DeadlineExceeded,
            "ingestion stream deadline exceeded",
        ),
    };
    send_error(
        &writer,
        correlation_id,
        protocol_error(code, message),
        state.config.limits,
    )
    .await;
}

async fn complete_ingestion(
    mut pending: PendingIngestion,
    correlation_id: u64,
    state: Arc<RuntimeState>,
    connection: Arc<ConnectionState>,
    writer: Arc<ConnectionWriter>,
) {
    struct AtomicGuard(Arc<RuntimeState>);
    impl Drop for AtomicGuard {
        fn drop(&mut self) {
            self.0.active_atomic.fetch_sub(1, Ordering::AcqRel);
            self.0.atomic_finished.notify_waiters();
        }
    }
    let _guard = AtomicGuard(Arc::clone(&state));
    struct CancellationGuard {
        connection: Arc<ConnectionState>,
        request_id: String,
    }
    impl Drop for CancellationGuard {
        fn drop(&mut self) {
            self.connection
                .cancellations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&self.request_id);
        }
    }
    let _cancellation_guard = CancellationGuard {
        connection: Arc::clone(&connection),
        request_id: pending.request_id.clone(),
    };
    let response_deadline = pending.deadline;
    let response_cancellation = pending.cancellation.clone();

    if pending.budget.consumed() != pending.start.expected_content_bytes {
        send_error(
            &writer,
            correlation_id,
            protocol_error(
                v1::ErrorCode::InvalidRequest,
                "content length does not match declaration",
            ),
            state.config.limits,
        )
        .await;
        return;
    }
    if let Some(digest) = pending.digest.take() {
        let actual = digest.finalize();
        if pending.start.expected_sha256.is_empty() {
            if !cfg!(feature = "experimental-pdf-render")
                || !pending.start.pdf_images_consented
                || pending.start.media_type != "application/pdf"
                || pending.start.expected_content_bytes > state.config.limits.max_stream_bytes()
            {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::InvalidRequest,
                        "PDF spool requires a declared SHA-256 digest",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            }
            pending.start.expected_sha256 = actual.to_vec();
        } else if actual.as_slice() != pending.start.expected_sha256 {
            send_error(
                &writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::InvalidRequest,
                    "PDF SHA-256 does not match declaration",
                ),
                state.config.limits,
            )
            .await;
            return;
        }
    }
    tokio::select! {
        () = connection.disconnected.cancelled() => return,
        () = tokio::time::sleep_until(pending.deadline) => {
            send_error(
                &writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::DeadlineExceeded,
                    "ingestion stream deadline exceeded",
                ),
                state.config.limits,
            ).await;
            return;
        }
        () = pending.cancellation.cancelled() => {
            send_error(
                &writer,
                correlation_id,
                protocol_error(v1::ErrorCode::Cancelled, "ingestion cancelled"),
                state.config.limits,
            ).await;
            return;
        }
        () = tokio::time::sleep(state.config.atomic_ingestion_delay) => {}
    }
    #[cfg(feature = "experimental-large-pdf")]
    let mut pdf_text = None;
    let content = match pending.content {
        PendingContent::Memory(content) => content,
        PendingContent::PdfSpool(file) => {
            #[cfg(feature = "experimental-large-pdf")]
            {
                if state.ingestion_backend.is_none() {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::LimitExceeded,
                            "large PDF text indexing backend is unavailable",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                let converted = pdf_text_child::convert_spool_in_worker(
                    file,
                    state.config.pdf_child_executable.as_deref(),
                    &pending.start.expected_sha256,
                    pending.start.pdf_images_consented,
                    &pending.cancellation,
                    pending.deadline,
                    &connection.disconnected,
                )
                .await;
                match converted {
                    Ok(pdf) => {
                        pdf_text = Some(pdf);
                        Vec::new()
                    }
                    Err(error) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::Internal,
                                format!("large PDF text conversion failed: {error}"),
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                }
            }
            #[cfg(not(feature = "experimental-large-pdf"))]
            {
                drop(file);
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::LimitExceeded,
                        "large PDF conversion is not yet available",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            }
        }
    };
    let document_id = pending.start.document_id;
    let metadata = pending
        .start
        .metadata
        .into_iter()
        .map(|entry| (entry.key, entry.value))
        .collect::<BTreeMap<_, _>>();
    if let Some(backend) = &state.ingestion_backend {
        let input = WorkerIngestionInput {
            job_id: pending.request_id,
            tenant_id: pending.scope.tenant_id,
            library_id: pending.scope.library_id,
            document_id,
            media_type: pending.start.media_type,
            pdf_images_consented: pending.start.pdf_images_consented,
            metadata,
            content,
            #[cfg(feature = "experimental-large-pdf")]
            pdf_text,
        };
        let job_id = match backend.enqueue(input, pending.cancellation) {
            Ok(job_id) => job_id,
            Err(error) => {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Internal, &error),
                    state.config.limits,
                )
                .await;
                return;
            }
        };
        send_payload_until(
            &writer,
            correlation_id,
            v1::server_frame::Payload::IngestionAccepted(v1::IngestionAccepted { job_id }),
            state.config.limits,
            response_deadline,
            Some(&response_cancellation),
        )
        .await;
        return;
    }
    state
        .documents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(Arc::new(Document {
            tenant_id: pending.scope.tenant_id.clone(),
            library_id: pending.scope.library_id.clone(),
            document_id: document_id.clone(),
            metadata,
            content,
        }));
    let job_id = format!("job-{}", state.next_job.fetch_add(1, Ordering::Relaxed));
    {
        let mut jobs = state
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::make_mut(&mut *jobs).insert(
            job_id.clone(),
            Arc::new(Job {
                tenant_id: pending.scope.tenant_id,
                library_id: pending.scope.library_id,
                document_id,
            }),
        );
    }
    send_payload_until(
        &writer,
        correlation_id,
        v1::server_frame::Payload::IngestionAccepted(v1::IngestionAccepted { job_id }),
        state.config.limits,
        response_deadline,
        Some(&response_cancellation),
    )
    .await;
}

async fn send_query_results(
    writer: &ConnectionWriter,
    correlation_id: u64,
    frames: Vec<v1::ServerFrame>,
    cancellation: CancellationToken,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    test_write_delay: Duration,
) {
    let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    for frame in frames {
        if tokio::time::Instant::now() >= deadline {
            send_error(
                writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::DeadlineExceeded,
                    "query stream deadline exceeded",
                ),
                limits,
            )
            .await;
            return;
        }

        tokio::select! {
            () = writer.disconnected.cancelled() => return,
            () = tokio::time::sleep_until(deadline) => {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::DeadlineExceeded,
                        "query stream deadline exceeded",
                    ),
                    limits,
                ).await;
                return;
            }
            () = cancellation.cancelled() => {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                    limits,
                ).await;
                return;
            }
            () = tokio::time::sleep(Duration::from_millis(2)) => {}
        }
        if !send_bounded_stream_frame(
            writer,
            &frame,
            &mut budget,
            limits,
            deadline,
            Some(&cancellation),
            test_write_delay,
        )
        .await
        {
            if cancellation.is_cancelled() {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                    limits,
                )
                .await;
            } else if tokio::time::Instant::now() >= deadline {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::DeadlineExceeded,
                        "query stream deadline exceeded",
                    ),
                    limits,
                )
                .await;
            }
            return;
        }
    }

    let completed = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
            payload: Some(v1::query_event::Payload::Completed(v1::QueryCompleted {
                result_count: count,
            })),
        })),
    };
    if !send_bounded_stream_frame(
        writer,
        &completed,
        &mut budget,
        limits,
        deadline,
        Some(&cancellation),
        Duration::ZERO,
    )
    .await
    {
        if cancellation.is_cancelled() {
            send_error(
                writer,
                correlation_id,
                protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                limits,
            )
            .await;
        } else if tokio::time::Instant::now() >= deadline {
            send_error(
                writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::DeadlineExceeded,
                    "query stream deadline exceeded",
                ),
                limits,
            )
            .await;
        }
        return;
    }
    let end = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
    };
    let _ = send_frame_until(writer, &end, limits, deadline, None, Duration::ZERO).await;
}

struct QueryScan {
    documents: Vec<Arc<Document>>,
    correlation_id: u64,
    scope: v1::ResourceScope,
    query: String,
    maximum_results: u32,
    cancellation: CancellationToken,
    disconnected: CancellationToken,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    test_scan_delay: Duration,
}

fn bounded_result_frames(
    correlation_id: u64,
    results: Vec<SearchResult>,
    cancellation: &CancellationToken,
    disconnected: &CancellationToken,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
) -> Result<Vec<v1::ServerFrame>, StreamPreparationError> {
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    let mut frames = Vec::with_capacity(results.len());
    for result in results {
        check_query_scan_state(cancellation, disconnected, deadline)?;
        let frame = v1::ServerFrame {
            correlation_id,
            payload: Some(v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                payload: Some(v1::query_event::Payload::Result(v1::QueryResult {
                    document_id: result.document_id,
                    score: result.score,
                    metadata: result
                        .metadata
                        .into_iter()
                        .map(|(key, value)| v1::MetadataEntry { key, value })
                        .collect(),
                    excerpt: result.excerpt,
                })),
            })),
        };
        limits
            .check_message_bytes(frame.encoded_len())
            .map_err(StreamPreparationError::Limit)?;
        budget
            .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
            .map_err(StreamPreparationError::Limit)?;
        frames.push(frame);
    }
    Ok(frames)
}

fn bounded_query_frames(scan: QueryScan) -> Result<Vec<v1::ServerFrame>, StreamPreparationError> {
    let QueryScan {
        documents,
        correlation_id,
        scope,
        query,
        maximum_results,
        cancellation,
        disconnected,
        limits,
        deadline,
        test_scan_delay,
    } = scan;
    let query = query.to_lowercase();
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    let mut frames = Vec::new();
    let maximum_results = usize::try_from(maximum_results).unwrap_or(usize::MAX);
    for document in documents {
        check_query_scan_state(&cancellation, &disconnected, deadline)?;
        if frames.len() >= maximum_results {
            break;
        }
        if document.tenant_id != scope.tenant_id || document.library_id != scope.library_id {
            continue;
        }
        delay_query_scan(test_scan_delay, &cancellation, &disconnected, deadline)?;
        let content = String::from_utf8_lossy(&document.content);
        let matches_query = content.to_lowercase().contains(&query);
        check_query_scan_state(&cancellation, &disconnected, deadline)?;
        if !matches_query {
            continue;
        }
        let frame = v1::ServerFrame {
            correlation_id,
            payload: Some(v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                payload: Some(v1::query_event::Payload::Result(v1::QueryResult {
                    document_id: document.document_id.clone(),
                    score: 1.0,
                    metadata: document
                        .metadata
                        .iter()
                        .map(|(key, value)| v1::MetadataEntry {
                            key: key.clone(),
                            value: value.clone(),
                        })
                        .collect(),
                    excerpt: content.chars().take(256).collect(),
                })),
            })),
        };
        limits
            .check_message_bytes(frame.encoded_len())
            .map_err(StreamPreparationError::Limit)?;
        budget
            .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
            .map_err(StreamPreparationError::Limit)?;
        frames.push(frame);
    }
    Ok(frames)
}

fn check_query_scan_state(
    cancellation: &CancellationToken,
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    if cancellation.is_cancelled() || disconnected.is_cancelled() {
        return Err(StreamPreparationError::Cancelled);
    }
    if tokio::time::Instant::now() >= deadline {
        return Err(StreamPreparationError::Deadline);
    }
    Ok(())
}

fn delay_query_scan(
    delay: Duration,
    cancellation: &CancellationToken,
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    let delay_deadline = std::time::Instant::now()
        .checked_add(delay)
        .unwrap_or_else(std::time::Instant::now);
    loop {
        check_query_scan_state(cancellation, disconnected, deadline)?;
        let remaining = delay_deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

async fn send_bounded_stream_frame(
    writer: &ConnectionWriter,
    frame: &v1::ServerFrame,
    budget: &mut StreamBudget,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    cancellation: Option<&CancellationToken>,
    test_write_delay: Duration,
) -> bool {
    if limits.check_message_bytes(frame.encoded_len()).is_err() {
        send_error(
            writer,
            frame.correlation_id,
            protocol_error(
                v1::ErrorCode::LimitExceeded,
                "response message limit exceeded",
            ),
            limits,
        )
        .await;
        return false;
    }
    if budget
        .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
        .is_err()
    {
        send_error(
            writer,
            frame.correlation_id,
            protocol_error(
                v1::ErrorCode::LimitExceeded,
                "response stream limit exceeded",
            ),
            limits,
        )
        .await;
        return false;
    }
    send_frame_until(
        writer,
        frame,
        limits,
        deadline,
        cancellation,
        test_write_delay,
    )
    .await
}

async fn send_event_snapshot(
    writer: &ConnectionWriter,
    correlation_id: u64,
    frames: Vec<v1::ServerFrame>,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
) {
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    for frame in frames {
        if !send_bounded_stream_frame(
            writer,
            &frame,
            &mut budget,
            limits,
            deadline,
            None,
            Duration::ZERO,
        )
        .await
        {
            return;
        }
    }
    let end = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
    };
    let _ = send_frame_until(writer, &end, limits, deadline, None, Duration::ZERO).await;
}

struct EventScan {
    jobs: Arc<HashMap<String, Arc<Job>>>,
    correlation_id: u64,
    scope: v1::ResourceScope,
    disconnected: CancellationToken,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    test_scan_delay: Duration,
    test_phase_bytes: usize,
}

fn bounded_event_frames(scan: EventScan) -> Result<Vec<v1::ServerFrame>, StreamPreparationError> {
    let EventScan {
        jobs,
        correlation_id,
        scope,
        disconnected,
        limits,
        deadline,
        test_scan_delay,
        test_phase_bytes,
    } = scan;
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    let mut frames = Vec::new();
    for (job_id, job) in jobs.iter() {
        check_event_scan_state(&disconnected, deadline)?;
        if job.tenant_id != scope.tenant_id || job.library_id != scope.library_id {
            continue;
        }
        delay_event_scan(test_scan_delay, &disconnected, deadline)?;
        let frame = v1::ServerFrame {
            correlation_id,
            payload: Some(v1::server_frame::Payload::WorkerEvent(v1::WorkerEvent {
                payload: Some(v1::worker_event::Payload::Progress(v1::Progress {
                    operation_id: job_id.clone(),
                    phase: if test_phase_bytes == 0 {
                        "completed".to_owned()
                    } else {
                        "x".repeat(test_phase_bytes)
                    },
                    completed_units: 1,
                    total_units: 1,
                })),
            })),
        };
        limits
            .check_message_bytes(frame.encoded_len())
            .map_err(StreamPreparationError::Limit)?;
        budget
            .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
            .map_err(StreamPreparationError::Limit)?;
        frames.push(frame);
    }
    Ok(frames)
}

fn check_event_scan_state(
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    if disconnected.is_cancelled() {
        return Err(StreamPreparationError::Cancelled);
    }
    if tokio::time::Instant::now() >= deadline {
        return Err(StreamPreparationError::Deadline);
    }
    Ok(())
}

fn delay_event_scan(
    delay: Duration,
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    let delay_deadline = std::time::Instant::now()
        .checked_add(delay)
        .unwrap_or_else(std::time::Instant::now);
    loop {
        check_event_scan_state(disconnected, deadline)?;
        let remaining = delay_deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

async fn send_frame_until(
    writer: &ConnectionWriter,
    frame: &v1::ServerFrame,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    cancellation: Option<&CancellationToken>,
    test_write_delay: Duration,
) -> bool {
    enum SendOutcome {
        Written,
        Stopped,
        TransportFailed,
    }

    let cancelled = async {
        if let Some(cancellation) = cancellation {
            cancellation.cancelled().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    let write = async {
        let mut transport = writer.transport.lock().await;
        if !test_write_delay.is_zero() {
            tokio::time::sleep(test_write_delay).await;
        }
        write_frame(&mut *transport, frame, limits.max_message_bytes()).await
    };
    let outcome = tokio::select! {
        biased;
        () = writer.disconnected.cancelled() => SendOutcome::Stopped,
        () = cancelled => SendOutcome::Stopped,
        () = tokio::time::sleep_until(deadline) => SendOutcome::Stopped,
        result = write => if result.is_ok() {
            SendOutcome::Written
        } else {
            SendOutcome::TransportFailed
        },
    };
    if matches!(outcome, SendOutcome::TransportFailed) {
        writer.disconnected.cancel();
    }
    matches!(outcome, SendOutcome::Written)
}

async fn send_payload(
    writer: &ConnectionWriter,
    correlation_id: u64,
    payload: v1::server_frame::Payload,
    limits: ProtocolLimits,
) {
    let deadline = deadline_after(limits.deadline(fm_semantic_protocol::DeadlineKind::Request));
    send_payload_until(writer, correlation_id, payload, limits, deadline, None).await;
}

async fn send_payload_until(
    writer: &ConnectionWriter,
    correlation_id: u64,
    payload: v1::server_frame::Payload,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    cancellation: Option<&CancellationToken>,
) {
    let response = v1::ServerFrame {
        correlation_id,
        payload: Some(payload),
    };
    if !send_frame_until(
        writer,
        &response,
        limits,
        deadline,
        cancellation,
        Duration::ZERO,
    )
    .await
    {
        return;
    }
    let end = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
    };
    let _ = send_frame_until(writer, &end, limits, deadline, cancellation, Duration::ZERO).await;
}

async fn send_error(
    writer: &ConnectionWriter,
    correlation_id: u64,
    error: v1::ProtocolError,
    limits: ProtocolLimits,
) {
    send_payload(
        writer,
        correlation_id,
        v1::server_frame::Payload::Error(error),
        limits,
    )
    .await;
}

fn protocol_error(code: v1::ErrorCode, message: impl Into<String>) -> v1::ProtocolError {
    v1::ProtocolError {
        code: code.into(),
        message: message.into(),
        retryable: matches!(code, v1::ErrorCode::Unavailable),
        required_protocol_version: 0,
    }
}

fn negotiation_error(error: NegotiationError) -> v1::ProtocolError {
    match error {
        NegotiationError::Compatibility(error) => error.to_wire(),
        NegotiationError::InvalidVersionRange(_) => {
            protocol_error(v1::ErrorCode::InvalidRequest, error.to_string())
        }
    }
}

fn request_validation_error(error: RequestValidationError) -> v1::ProtocolError {
    let code = match error {
        RequestValidationError::DeclaredContentTooLarge | RequestValidationError::ChunkTooLarge => {
            v1::ErrorCode::LimitExceeded
        }
        RequestValidationError::MissingSession
        | RequestValidationError::MissingScope
        | RequestValidationError::MissingRequestId
        | RequestValidationError::MissingPayload
        | RequestValidationError::MissingDocumentId
        | RequestValidationError::InvalidPdfDigest
        | RequestValidationError::EmptyQuery
        | RequestValidationError::InvalidConceptQuery
        | RequestValidationError::InvalidQueryIntent
        | RequestValidationError::InvalidMaximumResults
        | RequestValidationError::InvalidKnowledgeQueries { .. }
        | RequestValidationError::InvalidKnowledgePolicy
        | RequestValidationError::InvalidKnowledgeRoute => v1::ErrorCode::InvalidRequest,
        RequestValidationError::InvalidKnowledgeScopePartitions { .. } => {
            v1::ErrorCode::InvalidRequest
        }
        RequestValidationError::InvalidKnowledgeSourceRestriction { .. } => {
            v1::ErrorCode::LimitExceeded
        }
    };
    protocol_error(code, error.to_string())
}

fn secret_matches(expected: &LaunchSecret, presented: &[u8]) -> bool {
    let Ok(token) = SessionToken::new(expected.as_bytes().to_vec()) else {
        return false;
    };
    let Ok(presented) = SessionToken::new(presented.to_vec()) else {
        return false;
    };
    fm_semantic_protocol::Authenticator::new(token)
        .authenticate(Some(&presented))
        .is_ok()
}

fn session_matches(connection: &ConnectionState, session: Option<&v1::SessionContext>) -> bool {
    let Some(session) = session else {
        return false;
    };
    connection
        .session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|expected| {
            expected
                .expires_at
                .is_none_or(|expires_at| tokio::time::Instant::now() < expires_at)
                && expected.session_id == session.session_id
                && constant_time_eq(&expected.token, &session.session_token)
        })
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        difference |= usize::from(
            left.get(index).copied().unwrap_or_default()
                ^ right.get(index).copied().unwrap_or_default(),
        );
    }
    difference == 0
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Name of the file that records which launch identity the running desktop worker was started with.
const LAUNCH_IDENTITY_FILE: &str = "worker.launch-identity";

/// What a desktop worker was launched from: its executable (path, size and modification time),
/// the managed launch and the developer model pack. Equal identities mean the same worker can be
/// reused; a rebuilt executable or a different model changes it.
fn launch_identity(
    executable: &Path,
    managed: Option<&ManagedWorkerLaunch>,
    model_pack: Option<&Path>,
) -> String {
    let stamp = fs::metadata(executable).map_or_else(
        |_| executable.display().to_string(),
        |metadata| {
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_nanos());
            format!("{}|{}|{modified}", executable.display(), metadata.len())
        },
    );
    format!(
        "{stamp}|{managed:?}|{}",
        model_pack.map_or_else(String::new, |pack| pack.display().to_string())
    )
}

fn read_launch_identity(runtime_directory: &Path) -> Option<String> {
    fs::read_to_string(runtime_directory.join(LAUNCH_IDENTITY_FILE)).ok()
}

fn write_launch_identity(runtime_directory: &Path, identity: &str) -> Result<(), io::Error> {
    fs::write(runtime_directory.join(LAUNCH_IDENTITY_FILE), identity)
}

fn ensure_runtime_directory(directory: &Path) -> Result<(), io::Error> {
    std::fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))?;
        let mode = std::fs::metadata(directory)?.permissions().mode() & 0o777;
        if mode != 0o700 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "worker runtime directory is not owner-only",
            ));
        }
    }
    Ok(())
}

fn secure_file(file: &std::fs::File) -> Result<(), io::Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(windows)]
    let _ = file;
    Ok(())
}

fn write_secret_file(path: &Path, secret: &LaunchSecret) -> Result<(), io::Error> {
    use std::io::Write;

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)?;
    secure_file(&file)?;
    file.write_all(secret.as_bytes())?;
    file.sync_all()
}

fn read_secret_file(path: &Path) -> Result<LaunchSecret, ClientError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path)?.permissions().mode() & 0o077 != 0 {
            return Err(ClientError::InvalidSecretFile);
        }
    }
    let bytes = std::fs::read(path)?;
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| ClientError::InvalidSecretFile)?;
    Ok(LaunchSecret::from_bytes(bytes))
}

/// Runs the desktop worker from an owner-only per-user runtime directory.
///
/// A lifetime lock guarantees singleton ownership independently of launch
/// coordination.
///
/// # Errors
///
/// Returns a typed lock, secret, endpoint, permission, or transport failure.
pub async fn run_desktop_worker(
    runtime_directory: &Path,
    idle_timeout: Duration,
) -> Result<(), ServerError> {
    run_desktop_worker_with_factory(runtime_directory, idle_timeout, |config| {
        Ok(WorkerServer::new(config))
    })
    .await
}

pub(crate) async fn run_desktop_worker_with_factory<F>(
    runtime_directory: &Path,
    idle_timeout: Duration,
    factory: F,
) -> Result<(), ServerError>
where
    F: FnOnce(WorkerConfig) -> Result<WorkerServer, ServerError>,
{
    ensure_runtime_directory(runtime_directory)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(runtime_directory.join("worker.lock"))?;
    secure_file(&lock)?;
    fs2::FileExt::try_lock_exclusive(&lock).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            ServerError::AlreadyRunning
        } else {
            ServerError::Io(error)
        }
    })?;
    let pid_path = runtime_directory.join("worker.pid");
    let mut pid_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&pid_path)?;
    secure_file(&pid_file)?;
    {
        use std::io::Write;
        writeln!(pid_file, "{}", std::process::id())?;
        pid_file.sync_all()?;
    }
    let secret = read_secret_file(&runtime_directory.join("launch.secret")).map_err(|error| {
        ServerError::Io(io::Error::new(
            io::ErrorKind::PermissionDenied,
            error.to_string(),
        ))
    })?;
    let endpoint = Endpoint::for_runtime_directory(runtime_directory);
    let result = match factory(WorkerConfig::new(endpoint, secret).with_idle_timeout(idle_timeout))
    {
        Ok(server) => server.run().await,
        Err(error) => Err(error),
    };
    let _ = std::fs::remove_file(pid_path);
    drop(lock);
    result
}

#[cfg(unix)]
async fn connect_local(endpoint: &Endpoint) -> Result<BoxedIo, ClientError> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    let Endpoint::Unix(path) = endpoint;
    let verify_path = || {
        let metadata = std::fs::symlink_metadata(path).map_err(ClientError::Io)?;
        let current_uid = rustix::process::geteuid().as_raw();
        if !metadata.file_type().is_socket()
            || metadata.uid() != current_uid
            || metadata.mode() & 0o777 != 0o600
        {
            return Err(ClientError::InsecureEndpoint);
        }
        Ok(())
    };
    for attempt in 0..20 {
        match verify_path() {
            Ok(()) => break,
            Err(ClientError::InsecureEndpoint) if attempt < 19 => {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            Err(error) => return Err(error),
        }
    }
    let stream = tokio::net::UnixStream::connect(path)
        .await
        .map_err(ClientError::Io)?;
    verify_path()?;
    if stream.peer_cred().map_err(ClientError::Io)?.uid() != rustix::process::geteuid().as_raw() {
        return Err(ClientError::InsecureEndpoint);
    }
    Ok(Box::new(stream))
}

#[cfg(windows)]
async fn connect_local(endpoint: &Endpoint) -> Result<BoxedIo, ClientError> {
    use interprocess::local_socket::{ConnectOptions, ToFsName};
    use interprocess::os::windows::local_socket::NamedPipe;

    let Endpoint::Windows(name) = endpoint;
    if !is_local_named_pipe_endpoint(name) {
        return Err(ClientError::InsecureEndpoint);
    }
    let name = name
        .as_str()
        .to_fs_name::<NamedPipe>()
        .map_err(ClientError::Io)?;
    let stream = ConnectOptions::new()
        .name(name)
        .connect_tokio()
        .await
        .map_err(ClientError::Io)?;
    verify_current_user_only_pipe(&stream)?;
    Ok(Box::new(stream))
}

#[cfg(windows)]
fn current_user_only_security_descriptor()
-> Result<interprocess::os::windows::security_descriptor::SecurityDescriptor, io::Error> {
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;
    use widestring::U16CString;

    let current_user = windows_permissions::utilities::current_process_sid()?;
    let sddl = owner_only_pipe_sddl(&current_user.to_string())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let sddl = U16CString::from_str(sddl)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    SecurityDescriptor::deserialize(&sddl)
}

#[cfg(windows)]
fn verify_current_user_only_pipe(
    stream: &interprocess::local_socket::tokio::Stream,
) -> Result<(), ClientError> {
    use interprocess::local_socket::tokio::Stream as LocalSocketStream;
    use windows_permissions::constants::{
        AccessRights, AceType, SeObjectType, SecurityInformation,
    };

    let LocalSocketStream::NamedPipe(pipe) = stream;
    let current_user = windows_permissions::utilities::current_process_sid()
        .map_err(|_| insecure_pipe("current-user"))?;
    let descriptor = windows_permissions::wrappers::GetSecurityInfo(
        pipe.inner(),
        SeObjectType::SE_KERNEL_OBJECT,
        SecurityInformation::Owner | SecurityInformation::Dacl,
    )
    .map_err(|_| insecure_pipe("security-descriptor"))?;
    let dacl = descriptor
        .dacl()
        .ok_or_else(|| insecure_pipe("missing-dacl"))?;
    let mut current_user_has_full_access = false;
    if descriptor.owner() != Some(current_user.as_ref()) {
        return Err(insecure_pipe("owner"));
    }
    if dacl.len() == 0 {
        return Err(insecure_pipe("empty-dacl"));
    }
    for index in 0..dacl.len() {
        let ace = dacl
            .get_ace(index)
            .ok_or_else(|| insecure_pipe("missing-ace"))?;
        if ace.ace_type() != AceType::ACCESS_ALLOWED_ACE_TYPE {
            return Err(insecure_pipe("ace-type"));
        }
        if ace.sid() != Some(current_user.as_ref()) {
            return Err(insecure_pipe("ace-owner"));
        }
        current_user_has_full_access |= ace.mask().contains(AccessRights::GenericAll)
            || ace.mask().contains(AccessRights::FileAllAccess);
    }
    if !current_user_has_full_access {
        return Err(insecure_pipe("full-access"));
    }
    Ok(())
}

#[cfg(windows)]
fn insecure_pipe(reason: &'static str) -> ClientError {
    if cfg!(debug_assertions) {
        eprintln!("semantic worker pipe security rejection: {reason}");
    }
    ClientError::InsecureEndpoint
}

#[cfg(unix)]
async fn run_local(state: Arc<RuntimeState>) -> Result<(), ServerError> {
    use std::os::unix::fs::PermissionsExt;

    let Endpoint::Unix(path) = &state.config.endpoint;
    let parent = path
        .parent()
        .ok_or_else(|| ServerError::UnsafeRuntimeDirectory("endpoint has no parent".to_owned()))?;
    std::fs::create_dir_all(parent)?;
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    if path.exists() {
        match tokio::net::UnixStream::connect(path).await {
            Ok(_) => {
                return Err(ServerError::Io(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    "worker endpoint is already active",
                )));
            }
            Err(_) => std::fs::remove_file(path)?,
        }
    }
    let listener = tokio::net::UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    let mut connections = state.connections.subscribe();
    loop {
        let connection_count = *connections.borrow_and_update();
        if connection_count == 0 {
            tokio::select! {
                () = state.shutdown.cancelled() => break,
                () = tokio::time::sleep(state.config.idle_timeout) => break,
                accepted = listener.accept() => {
                    let (stream, _) = accepted?;
                    state
                        .connections
                        .send_modify(|count| *count = count.saturating_add(1));
                    let connection_state = Arc::clone(&state);
                    tokio::spawn(async move {
                        let _ = serve_connection(Box::new(stream), connection_state).await;
                    });
                }
            }
        } else {
            tokio::time::sleep(state.config.test_idle_wait_delay).await;
            tokio::select! {
                () = state.shutdown.cancelled() => break,
                changed = connections.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    let (stream, _) = accepted?;
                    state
                        .connections
                        .send_modify(|count| *count = count.saturating_add(1));
                    let connection_state = Arc::clone(&state);
                    tokio::spawn(async move {
                        let _ = serve_connection(Box::new(stream), connection_state).await;
                    });
                }
            }
        }
    }
    drop(listener);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Endpoint, LaunchSecret, WorkerConfig, launch_identity, read_launch_identity,
        write_launch_identity,
    };

    #[test]
    fn a_running_worker_is_reused_only_for_the_same_launch_identity() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let executable = directory.path().join("worker");
        std::fs::write(&executable, b"worker v1").expect("executable");
        let pack = directory.path().join("pack");
        let first = launch_identity(&executable, None, Some(&pack));
        write_launch_identity(directory.path(), &first).expect("identity written");

        assert_eq!(
            read_launch_identity(directory.path()).as_deref(),
            Some(first.as_str())
        );
        assert_eq!(launch_identity(&executable, None, Some(&pack)), first);
        let other_pack = directory.path().join("other-pack");
        assert_ne!(launch_identity(&executable, None, Some(&other_pack)), first);
        std::fs::write(&executable, b"worker version two, longer").expect("rebuilt executable");
        assert_ne!(launch_identity(&executable, None, Some(&pack)), first);
    }
    use std::path::Path;
    use std::time::Duration;

    #[tokio::test]
    async fn attached_connector_joins_a_running_worker_and_never_launches_one() {
        let root = tempfile::tempdir().expect("temporary runtime root");
        let runtime = root.path().join("worker-runtime");
        let connector = super::WorkerConnector::attached(&runtime);
        assert!(connector.is_attached());

        let absent = connector.connect().await.expect_err("no worker is running");
        assert!(matches!(
            absent,
            super::ClientError::Io(ref error) if error.kind() == std::io::ErrorKind::NotFound
        ));
        assert!(
            !runtime.exists(),
            "attaching must not create the desktop runtime directory"
        );

        super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
        let secret = LaunchSecret::generate();
        super::write_secret_file(&runtime.join("launch.secret"), &secret).expect("secret file");
        let endpoint = Endpoint::for_runtime_directory(&runtime);
        let server = tokio::spawn(
            super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret)).run(),
        );
        for _ in 0..200 {
            if endpoint.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let client = connector.connect().await.expect("join the running worker");
        assert_eq!(client.protocol_version(), 1);
        assert!(
            !runtime.join("launch.lock").exists(),
            "attaching must not take the desktop launch lock"
        );
        client.shutdown(Duration::from_millis(100)).await.unwrap();
        server.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_running_worker_kept_busy_by_another_client_is_reused_not_failed() {
        let root = tempfile::tempdir().expect("temporary runtime root");
        let runtime = root.path().join("worker-runtime");
        let executable = root.path().join("worker");
        std::fs::write(&executable, b"worker").expect("executable");
        let pack = root.path().join("pack");
        let connector = super::WorkerConnector::desktop(&runtime, &executable)
            .with_developer_model_pack_resolver(std::sync::Arc::new({
                let pack = pack.clone();
                move || Ok(Some(pack.clone()))
            }));
        super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
        let secret = LaunchSecret::generate();
        super::write_secret_file(&runtime.join("launch.secret"), &secret).expect("secret file");
        let endpoint = Endpoint::for_runtime_directory(&runtime);
        let server = tokio::spawn(
            super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret.clone())).run(),
        );
        for _ in 0..200 {
            if endpoint.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        // No launch identity was recorded, so the running worker does not match and must be
        // retired; the second client keeps it busy, so the retire is refused.
        let first = super::WorkerClient::connect(&endpoint, secret.clone())
            .await
            .expect("first client");
        let second = super::WorkerClient::connect(&endpoint, secret)
            .await
            .expect("second client");
        let kept = connector
            .reuse_existing_client(second, "identity")
            .await
            .expect("a busy worker is reused, not failed")
            .expect("the running worker is kept");
        drop(kept);
        // The dropped connection closes asynchronously; retry until the worker is alone.
        let mut attempts = 0;
        while let Err(super::ClientError::ShutdownBlocked { .. }) =
            first.shutdown(Duration::from_millis(100)).await
        {
            attempts += 1;
            assert!(attempts < 200, "the dropped client never disconnected");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        server.await.unwrap().unwrap();
    }

    struct TestTextEmbedder {
        identity: super::embedding::EmbeddingModelIdentity,
        vector: Vec<f32>,
    }

    impl super::ingestion::EmbeddingProvider for TestTextEmbedder {
        fn identity(&self) -> &super::embedding::EmbeddingModelIdentity {
            &self.identity
        }

        fn embed(
            &self,
            inputs: &[String],
            _cancellation: &super::CancellationToken,
        ) -> Result<Vec<Vec<f32>>, super::embedding::EmbeddingError> {
            Ok(inputs.iter().map(|_| self.vector.clone()).collect())
        }
    }

    #[tokio::test]
    async fn local_text_embeddings_use_the_active_model_and_role_without_an_index() {
        let root = tempfile::tempdir().expect("temporary root");
        let runtime = root.path().join("runtime");
        super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
        let endpoint = Endpoint::for_runtime_directory(&runtime);
        let secret = LaunchSecret::generate();
        let identity = super::embedding::EmbeddingModelIdentity {
            model_id: "example".into(),
            model_revision: "revision".into(),
            tokenizer: "tokenizer".into(),
            dimensions: 2,
            max_input_tokens: 512,
        };
        let server = tokio::spawn(
            super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret.clone()))
                .with_text_embeddings(
                    "fixture/1",
                    std::sync::Arc::new(TestTextEmbedder {
                        identity: identity.clone(),
                        vector: vec![1.0, 0.0],
                    }),
                    std::sync::Arc::new(TestTextEmbedder {
                        identity,
                        vector: vec![0.0, 1.0],
                    }),
                )
                .run(),
        );
        for _ in 0..200 {
            if endpoint.exists() {
                break;
            }
            if server.is_finished() {
                panic!("worker stopped before connecting: {:?}", server.await);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let client = super::WorkerClient::connect(&endpoint, secret)
            .await
            .expect("connect worker");
        let (model, vectors) = client
            .text_embeddings(&[], false, "")
            .await
            .expect("active model identity");
        assert!(vectors.is_empty());
        let inputs = ["receipt".to_owned()];
        assert_eq!(
            client
                .text_embeddings(&inputs, true, &model)
                .await
                .unwrap()
                .1,
            vec![vec![1.0, 0.0]]
        );
        assert_eq!(
            client
                .text_embeddings(&inputs, false, &model)
                .await
                .unwrap()
                .1,
            vec![vec![0.0, 1.0]]
        );
        assert!(
            client
                .text_embeddings(&inputs, true, "old-model")
                .await
                .is_err()
        );
        assert!(
            client
                .text_embeddings(&vec!["receipt".to_owned(); 33], true, &model)
                .await
                .is_err()
        );
        client.shutdown(Duration::from_millis(100)).await.unwrap();
        server.await.unwrap().unwrap();
    }

    #[cfg(feature = "zvec")]
    async fn spawn_photo_worker(
        backend: Option<std::sync::Arc<dyn super::photo_ipc::WorkerPhotoBackend>>,
    ) -> (
        tempfile::TempDir,
        tokio::task::JoinHandle<Result<(), super::ServerError>>,
        super::WorkerClient,
    ) {
        let root = tempfile::tempdir().expect("temporary root");
        let runtime = root.path().join("runtime");
        super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
        let endpoint = Endpoint::for_runtime_directory(&runtime);
        let secret = LaunchSecret::generate();
        let mut server =
            super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret.clone()));
        if let Some(backend) = backend {
            server = server.with_photo_vectors(backend);
        }
        let server = tokio::spawn(server.run());
        for _ in 0..200 {
            if endpoint.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let client = super::WorkerClient::connect(&endpoint, secret)
            .await
            .expect("connect worker");
        (root, server, client)
    }

    #[cfg(feature = "zvec")]
    #[tokio::test]
    async fn photo_vectors_embed_search_status_and_delete_over_ipc_by_opaque_id() {
        use fm_semantic_protocol::v1::photo_vector_request::Operation;
        use fm_semantic_protocol::v1::photo_vector_response::Result as Outcome;
        let data = tempfile::tempdir().expect("data");
        let service = crate::photo_vectors::tests::service(data.path());
        let (_root, server, client) = spawn_photo_worker(Some(std::sync::Arc::new(service))).await;
        assert!(client.supports(fm_semantic_protocol::v1::Capability::PhotoVectors));
        let scope = || super::IngestionScope::new("device-local", "library");
        for (id, content) in [("p-red", "red"), ("p-blue", "blue")] {
            let outcome = client
                .photo_vectors(
                    scope(),
                    Operation::Embed(fm_semantic_protocol::v1::PhotoEmbed {
                        photo_id: id.to_owned(),
                        media_type: "image/jpeg".to_owned(),
                        content: content.as_bytes().to_vec(),
                        modified_at_ms: 1,
                    }),
                )
                .await
                .expect("embed");
            assert!(matches!(outcome, Outcome::Embedded(_)));
        }
        let Outcome::Results(results) = client
            .photo_vectors(
                scope(),
                Operation::Search(fm_semantic_protocol::v1::PhotoSearch {
                    query: "red".to_owned(),
                    maximum_results: 5,
                }),
            )
            .await
            .expect("search")
        else {
            panic!("expected results");
        };
        assert_eq!(
            results.hits.first().map(|hit| hit.photo_id.as_str()),
            Some("p-red")
        );
        let Outcome::Status(status) = client
            .photo_vectors(
                scope(),
                Operation::Status(fm_semantic_protocol::v1::PhotoStatusQuery {}),
            )
            .await
            .expect("status")
        else {
            panic!("expected status");
        };
        assert_eq!((status.stored, status.dimensions), (2, 4));
        assert!(status.images);
        // Caption text goes in a scope of its own and never shows in image search.
        let text_scope = || super::IngestionScope::new("device-local", "library-captions");
        let outcome = client
            .photo_vectors(
                text_scope(),
                Operation::TextEmbed(fm_semantic_protocol::v1::PhotoTextEmbed {
                    photo_id: "p-green".to_owned(),
                    text: "green".to_owned(),
                }),
            )
            .await
            .expect("text embed");
        assert!(matches!(outcome, Outcome::Embedded(_)));
        let Outcome::Results(text_hits) = client
            .photo_vectors(
                text_scope(),
                Operation::Search(fm_semantic_protocol::v1::PhotoSearch {
                    query: "green".to_owned(),
                    maximum_results: 5,
                }),
            )
            .await
            .expect("text search")
        else {
            panic!("expected results");
        };
        assert_eq!(text_hits.hits.len(), 1);
        assert_eq!(text_hits.hits[0].photo_id, "p-green");
        // Neighbours and label scores work on stored vectors by opaque id (task 0433).
        let Outcome::Results(near) = client
            .photo_vectors(
                scope(),
                Operation::Neighbours(fm_semantic_protocol::v1::PhotoNeighbours {
                    photo_id: "p-red".to_owned(),
                    maximum_results: 5,
                }),
            )
            .await
            .expect("neighbours")
        else {
            panic!("expected results");
        };
        assert_eq!(near.hits.len(), 1);
        assert_eq!(near.hits[0].photo_id, "p-blue");
        let Outcome::LabelScores(scored) = client
            .photo_vectors(
                scope(),
                Operation::LabelScores(fm_semantic_protocol::v1::PhotoLabelScores {
                    photo_ids: vec!["p-red".to_owned(), "unknown".to_owned()],
                    labels: vec!["red".to_owned(), "blue".to_owned()],
                }),
            )
            .await
            .expect("label scores")
        else {
            panic!("expected label scores");
        };
        assert_eq!(scored.rows.len(), 1);
        assert!(scored.rows[0].scores[0] > scored.rows[0].scores[1]);
        let Outcome::Deleted(deleted) = client
            .photo_vectors(
                scope(),
                Operation::Delete(fm_semantic_protocol::v1::PhotoDelete {
                    photo_ids: vec!["p-red".to_owned(), "unknown".to_owned()],
                }),
            )
            .await
            .expect("delete")
        else {
            panic!("expected deletion");
        };
        assert_eq!(deleted.removed, 1);
        // Oversized content is refused with a typed error.
        let refused = client
            .photo_vectors(
                scope(),
                Operation::Embed(fm_semantic_protocol::v1::PhotoEmbed {
                    photo_id: "big".to_owned(),
                    media_type: "image/jpeg".to_owned(),
                    content: vec![0; crate::photo_vectors::MAX_PHOTO_BYTES + 1],
                    modified_at_ms: 1,
                }),
            )
            .await;
        assert!(refused.is_err());
        client.shutdown(Duration::from_millis(100)).await.unwrap();
        server.await.unwrap().unwrap();
    }

    #[cfg(feature = "zvec")]
    #[tokio::test]
    async fn a_worker_without_a_gemma_image_backend_does_not_advertise_photo_vectors() {
        use fm_semantic_protocol::v1::photo_vector_request::Operation;
        let (_root, server, client) = spawn_photo_worker(None).await;
        assert!(!client.supports(fm_semantic_protocol::v1::Capability::PhotoVectors));
        assert!(matches!(
            client
                .photo_vectors(
                    super::IngestionScope::new("device-local", "library"),
                    Operation::Status(fm_semantic_protocol::v1::PhotoStatusQuery {}),
                )
                .await,
            Err(super::ClientError::CapabilityUnavailable { .. })
        ));
        client.shutdown(Duration::from_millis(100)).await.unwrap();
        server.await.unwrap().unwrap();
    }

    #[test]
    fn authenticated_sessions_default_to_the_ipc_connection_lifetime() {
        let config = WorkerConfig::new(
            Endpoint::for_runtime_directory(Path::new("runtime")),
            LaunchSecret::from_bytes([1; 32]),
        );
        assert_eq!(config.session_lifetime, None);

        let expiring = config.with_session_lifetime(Duration::from_secs(60));
        assert_eq!(expiring.session_lifetime, Some(Duration::from_secs(60)));
    }
}

#[cfg(windows)]
async fn run_local(state: Arc<RuntimeState>) -> Result<(), ServerError> {
    use interprocess::local_socket::traits::tokio::Listener as _;
    use interprocess::local_socket::{ListenerOptions, ToFsName};
    use interprocess::os::windows::local_socket::{ListenerOptionsExt, NamedPipe};

    let Endpoint::Windows(name) = &state.config.endpoint;
    if !is_local_named_pipe_endpoint(name) {
        return Err(ServerError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "worker endpoint must be a local named pipe",
        )));
    }
    let name = name.as_str().to_fs_name::<NamedPipe>()?;
    let listener = ListenerOptions::new()
        .name(name)
        .security_descriptor(current_user_only_security_descriptor()?)
        .create_tokio()?;
    let mut connections = state.connections.subscribe();
    loop {
        let connection_count = *connections.borrow_and_update();
        let stream = if connection_count == 0 {
            tokio::select! {
                () = state.shutdown.cancelled() => break,
                () = tokio::time::sleep(state.config.idle_timeout) => break,
                accepted = listener.accept() => accepted?,
            }
        } else {
            tokio::time::sleep(state.config.test_idle_wait_delay).await;
            tokio::select! {
                () = state.shutdown.cancelled() => break,
                changed = connections.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    continue;
                },
                accepted = listener.accept() => accepted?,
            }
        };
        state
            .connections
            .send_modify(|count| *count = count.saturating_add(1));
        let connection_state = Arc::clone(&state);
        tokio::spawn(async move {
            let _ = serve_connection(Box::new(stream), connection_state).await;
        });
    }
    Ok(())
}
