//! Shared test helpers: spawns the real Axum host on an ephemeral port with
//! workspace storage isolated to a temp directory, so integration tests
//! never touch the developer's real platform config directory.

use std::net::{IpAddr, Ipv4Addr};

use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use std::sync::Arc;

/// A native path as a validated `file:` URI. Formatting the path into the URI
/// instead only produces a valid result for POSIX paths: a Windows path yields
/// `file://C:\dir`, which the domain layer rejects.
#[allow(dead_code)]
pub(crate) fn file_uri(path: &std::path::Path) -> String {
    fm_domain::Location::from_native_path(path)
        .expect("test fixture path must be an absolute native path")
        .uri
}

/// A spawned test server plus the `TempDir` its workspace storage lives in.
///
/// The `TempDir` must be kept alive for the duration of the test (dropping it
/// deletes the directory), so it is returned alongside the server handle
/// rather than being an internal detail.
pub(crate) struct TestServer {
    pub(crate) base_url: String,
    pub(crate) handle: tokio::task::JoinHandle<()>,
    /// The runtime serving requests: its workers have room for the deep request futures of a
    /// debug build, which a test thread's default 2 MiB stack has not had since the router grew.
    runtime: Option<tokio::runtime::Runtime>,
    #[allow(dead_code)]
    pub(crate) event_bus: EventBus,
    #[allow(dead_code)]
    pub(crate) session: fm_server::DevelopmentSession,
    _workspace_directory: tempfile::TempDir,
}

/// Runs `build` on a thread with a 16 MiB stack inside the current runtime. Composing a
/// [`FileManagerService`] is a large synchronous call whose debug-build frames come close to a
/// test thread's default 2 MiB stack.
#[allow(dead_code)]
pub(crate) fn build_with_room<T: Send + 'static>(build: impl FnOnce() -> T + Send + 'static) -> T {
    let runtime = tokio::runtime::Handle::current();
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let _guard = runtime.enter();
            build()
        })
        .expect("builder thread starts")
        .join()
        .expect("service builds")
}

/// Runs `future` to completion on a current-thread runtime living on a thread with a 16 MiB
/// stack, for a test whose own body is large enough to overflow the default 2 MiB test stack in a
/// debug build.
#[allow(dead_code)]
pub(crate) fn run_with_room<F>(future: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let outcome = std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test runtime starts")
                .block_on(future);
        })
        .expect("test thread starts")
        .join();
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

impl TestServer {
    #[allow(dead_code)]
    pub(crate) async fn spawn() -> Self {
        let workspace_directory =
            tempfile::tempdir().expect("must create a temp workspace directory");
        let config = ServerConfig {
            bind_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            workspace_directory: workspace_directory.path().to_path_buf(),
            settings_directory: workspace_directory.path().join("config"),
            // These route tests exercise application behaviour, not the
            // auth/roots security surface (task 0064 covers that in
            // `tests/it/security.rs` with its own explicit configs), so the
            // shared spawn helper opts into the documented, logged dev-mode
            // relaxation rather than requiring every test to mint a token.
            dev_mode_auth_disabled: true,
            ..ServerConfig::default()
        };
        let event_bus = EventBus::new(8);
        let service_config = fm_application::ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            config.workspace_directory.clone(),
            config.settings_directory.clone(),
        )
        .events(event_bus.clone());
        let service = Arc::new(build_with_room(move || {
            FileManagerService::from_config(service_config)
        }));
        Self::spawn_with_service(config, service, workspace_directory).await
    }

    pub(crate) async fn spawn_with_service(
        config: ServerConfig,
        service: Arc<FileManagerService>,
        workspace_directory: tempfile::TempDir,
    ) -> Self {
        let event_bus = service.event_bus().clone();
        let session = fm_server::DevelopmentSession::new();
        // Composing the router is one large synchronous call, which a debug build's default 2 MiB
        // test stack no longer holds once the routes passed a few hundred.
        let router = build_with_room({
            let config = config.clone();
            let session = session.clone();
            move || fm_server::build_router_with_service_and_session(&config, service, session)
        });

        let listener = std::net::TcpListener::bind((config.bind_address, config.port))
            .expect("failed to bind an ephemeral port");
        listener
            .set_nonblocking(true)
            .expect("listener becomes non-blocking");
        let addr = listener
            .local_addr()
            .expect("bound listener must have a local address");

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(16 * 1024 * 1024)
            .enable_all()
            .build()
            .expect("server runtime starts");
        let handle = runtime.spawn(async move {
            let listener =
                tokio::net::TcpListener::from_std(listener).expect("listener joins the runtime");
            axum::serve(listener, router)
                .await
                .expect("test server exited unexpectedly");
        });

        // A server on every interface is reached through loopback: Windows refuses to connect
        // to the unspecified address itself.
        let reachable = if addr.ip().is_unspecified() {
            std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, addr.port()))
        } else {
            addr
        };
        Self {
            base_url: format!("http://{reachable}"),
            handle,
            runtime: Some(runtime),
            event_bus,
            session,
            _workspace_directory: workspace_directory,
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}
