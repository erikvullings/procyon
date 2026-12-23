use super::*;

pub(crate) fn protocol_error(code: v1::ErrorCode, message: impl Into<String>) -> v1::ProtocolError {
    v1::ProtocolError {
        code: code.into(),
        message: message.into(),
        retryable: matches!(code, v1::ErrorCode::Unavailable),
        required_protocol_version: 0,
    }
}

pub(crate) fn negotiation_error(error: NegotiationError) -> v1::ProtocolError {
    match error {
        NegotiationError::Compatibility(error) => error.to_wire(),
        NegotiationError::InvalidVersionRange(_) => {
            protocol_error(v1::ErrorCode::InvalidRequest, error.to_string())
        }
    }
}

pub(crate) fn request_validation_error(error: RequestValidationError) -> v1::ProtocolError {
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

pub(crate) fn secret_matches(expected: &LaunchSecret, presented: &[u8]) -> bool {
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

pub(crate) fn session_matches(
    connection: &ConnectionState,
    session: Option<&v1::SessionContext>,
) -> bool {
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

pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        difference |= usize::from(
            left.get(index).copied().unwrap_or_default()
                ^ right.get(index).copied().unwrap_or_default(),
        );
    }
    difference == 0
}

pub(crate) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Name of the file that records which launch identity the running desktop worker was started with.
pub(crate) const LAUNCH_IDENTITY_FILE: &str = "worker.launch-identity";

/// What a desktop worker was launched from: its executable (path, size and modification time),
/// the managed launch and the developer model pack. Equal identities mean the same worker can be
/// reused; a rebuilt executable or a different model changes it.
pub(crate) fn launch_identity(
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

pub(crate) fn read_launch_identity(runtime_directory: &Path) -> Option<String> {
    fs::read_to_string(runtime_directory.join(LAUNCH_IDENTITY_FILE)).ok()
}

pub(crate) fn write_launch_identity(
    runtime_directory: &Path,
    identity: &str,
) -> Result<(), io::Error> {
    fs::write(runtime_directory.join(LAUNCH_IDENTITY_FILE), identity)
}

pub(crate) fn ensure_runtime_directory(directory: &Path) -> Result<(), io::Error> {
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

pub(crate) fn secure_file(file: &std::fs::File) -> Result<(), io::Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(windows)]
    let _ = file;
    Ok(())
}

pub(crate) fn write_secret_file(path: &Path, secret: &LaunchSecret) -> Result<(), io::Error> {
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

pub(crate) fn read_secret_file(path: &Path) -> Result<LaunchSecret, ClientError> {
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
pub(crate) async fn connect_local(endpoint: &Endpoint) -> Result<BoxedIo, ClientError> {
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
pub(crate) async fn connect_local(endpoint: &Endpoint) -> Result<BoxedIo, ClientError> {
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
pub(crate) fn current_user_only_security_descriptor()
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
pub(crate) fn verify_current_user_only_pipe(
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
pub(crate) fn insecure_pipe(reason: &'static str) -> ClientError {
    if cfg!(debug_assertions) {
        eprintln!("semantic worker pipe security rejection: {reason}");
    }
    ClientError::InsecureEndpoint
}

#[cfg(unix)]
pub(crate) async fn run_local(state: Arc<RuntimeState>) -> Result<(), ServerError> {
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

#[cfg(windows)]
pub(crate) async fn run_local(state: Arc<RuntimeState>) -> Result<(), ServerError> {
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
