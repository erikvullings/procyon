use super::*;

// One long-lived value per connector; boxing `Desktop` would only add indirection to every match.
#[allow(clippy::large_enum_variant)]
pub(crate) enum ConnectorSource {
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
    pub(crate) executable: PathBuf,
    pub(crate) data_directory: PathBuf,
    pub(crate) native_library_directory: PathBuf,
    pub(crate) model: ManagedModel,
    pub(crate) ocrmypdf_executable: Option<PathBuf>,
    pub(crate) ocr_retention_directory: Option<PathBuf>,
    pub(crate) face_models: Option<face_models::InstalledFaceModelSpec>,
    #[cfg(feature = "gemma-launch")]
    pub(crate) development_cpu_images: bool,
    #[cfg(feature = "gemma-launch")]
    pub(crate) forced_cpu: bool,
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
    pub(crate) fn with_host_cpu_override(self, value: Option<&std::ffi::OsStr>) -> Self {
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
pub(crate) fn sanitize_ocrmypdf_executable(executable: Option<PathBuf>) -> Option<PathBuf> {
    executable.filter(|path| path.is_absolute() && path.is_file())
}

/// Accepts only an absolute path to an existing directory.
pub(crate) fn sanitize_ocr_retention_directory(directory: Option<PathBuf>) -> Option<PathBuf> {
    directory.filter(|path| path.is_absolute() && path.is_dir())
}

/// Sets (or clears, so a host environment value cannot leak through) the
/// worker's OCR output-retention directory.
pub(crate) fn configure_ocr_retention(
    command: &mut std::process::Command,
    directory: Option<PathBuf>,
) {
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
    pub(crate) endpoint: Endpoint,
    pub(crate) source: ConnectorSource,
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

    pub(crate) fn worker_process_marker_is_released(&self) -> bool {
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
    pub(crate) async fn reuse_existing_client(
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

pub(crate) fn configure_developer_native_library(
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

pub(crate) const fn developer_library_path_variable() -> Option<&'static str> {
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
pub(crate) fn resolve_developer_model_pack(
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

pub(crate) fn resolve_managed_worker(
    resolver: &ManagedWorkerResolver,
) -> Result<ManagedWorkerLaunch, ClientError> {
    validate_managed_launch(resolver().map_err(ClientError::InvalidManagedComponents)?)
}

pub(crate) fn validate_managed_launch(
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
pub(crate) fn managed_launch_arguments(launch: &ManagedWorkerLaunch) -> Vec<std::ffi::OsString> {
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

pub(crate) fn configure_developer_ocr(
    command: &mut std::process::Command,
    resolver: &DeveloperOcrExecutableResolver,
) {
    command.env_remove(fm_semantic_docling::OCRMYPDF_ENABLED_ENV);
    if let Some(path) = sanitize_ocrmypdf_executable(resolver()) {
        command.arg("--ocrmypdf-executable").arg(path);
    }
}
