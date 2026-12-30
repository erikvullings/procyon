//! Axum host for the file manager backend (spec §2.2, §8, §9, §21, §33 step 2).
//!
//! The SSE endpoint arrives in task 0032. Handlers stay thin: all behaviour
//! lives in `fm-application`.

use std::net::IpAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use fm_server::config::{ServerConfig, ServerFileConfig};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Command line and environment configuration for the Axum host.
///
/// Precedence, highest to lowest: CLI flag/environment variable, then
/// `--config` file (spec §22, task 0064), then the built-in default.
#[derive(Parser, Debug)]
#[command(name = "fm-server", about = "File manager backend")]
struct Cli {
    /// Set by the server itself when it restarts to hide the passphrase (task 0522).
    #[arg(long, hide = true, global = true)]
    passphrase_from_stdin: bool,
    /// Subcommand to run instead of serving (task 0009). Absent means "serve".
    #[command(subcommand)]
    command: Option<Command>,
    /// Path to a server-mode configuration file (TOML), separate from the
    /// desktop app's settings (task 0064).
    #[arg(long = "config", env = "FM_SERVER_CONFIG")]
    config: Option<PathBuf>,
    /// Portable mode: keep settings, caches and logs in this folder instead of the user profile.
    /// A file named `portable` next to the program does the same.
    #[arg(long = "data-dir", env = "FM_SERVER_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// Address to bind to. Defaults to loopback (spec §22).
    #[arg(long, env = "FM_SERVER_BIND")]
    bind: Option<IpAddr>,
    /// Port to bind to.
    #[arg(long, env = "FM_SERVER_PORT")]
    port: Option<u16>,
    /// Origins allowed to make cross-origin requests. Repeat to allow several;
    /// omit to allow none (spec §22, no wildcard CORS).
    #[arg(
        long = "cors-origin",
        env = "FM_SERVER_CORS_ORIGIN",
        value_delimiter = ','
    )]
    cors_origin: Vec<String>,
    /// Filesystem roots the server is permitted to expose (task 0064).
    #[arg(long = "root", env = "FM_SERVER_ROOT", value_delimiter = ',')]
    root: Vec<PathBuf>,
    /// Maximum accepted request body size, in bytes (task 0064).
    #[arg(long = "max-body-bytes", env = "FM_SERVER_MAX_BODY_BYTES")]
    max_body_bytes: Option<usize>,
    /// Maximum mutating requests accepted per second, server-wide (task 0064).
    #[arg(
        long = "max-mutations-per-second",
        env = "FM_SERVER_MAX_MUTATIONS_PER_SECOND"
    )]
    max_mutations_per_second: Option<u32>,
    /// PEM certificate chain path for direct TLS termination. Requires
    /// `--tls-key` to also be set (task 0064).
    #[arg(long = "tls-cert", env = "FM_SERVER_TLS_CERT")]
    tls_cert: Option<PathBuf>,
    /// Where saved credentials are kept: `auto` (OS store; on Linux an encrypted file keyed from the
    /// Secret Service, or from
    /// `FM_CREDENTIALS_KEY_FILE`/`FM_CREDENTIALS_PASSPHRASE` when set) or `memory` (task 0522).
    #[arg(
        long,
        env = "FM_SERVER_CREDENTIALS",
        value_enum,
        default_value = "auto"
    )]
    credentials: CredentialsArg,
    /// Host name the server is reachable under, besides loopback (repeatable). Other `Host`
    /// headers are refused with 421 (task 0521).
    #[arg(
        long = "public-host",
        env = "FM_SERVER_PUBLIC_HOSTS",
        value_delimiter = ','
    )]
    public_host: Vec<String>,
    /// PEM private key path for direct TLS termination. Requires
    /// `--tls-cert` to also be set (task 0064).
    #[arg(long = "tls-key", env = "FM_SERVER_TLS_KEY")]
    tls_key: Option<PathBuf>,
    /// DEVELOPMENT ONLY: Disable authentication checks. Logged at startup
    /// and impossible when binding to non-loopback addresses (task 0064).
    #[arg(long, env = "FM_SERVER_DEV_MODE_AUTH_DISABLED")]
    dev_mode_auth_disabled: bool,
    /// Attach read-only to the desktop app's semantic library in this Procyon
    /// profile directory, through the desktop's running worker. Requires a
    /// loopback bind and authentication (task 0250).
    #[arg(
        long = "semantic-desktop-profile",
        env = "FM_SERVER_SEMANTIC_DESKTOP_PROFILE"
    )]
    semantic_desktop_profile: Option<PathBuf>,
    /// Let the Network section browse this server's local network (mDNS, WS-Discovery; sends
    /// multicast once a person turns it on in Settings). Off by default (task 0541).
    #[arg(long = "enable-discovery", env = "FM_SERVER_ENABLE_DISCOVERY")]
    enable_discovery: bool,
    /// Offer the embedded terminal on a server that would not by default (non-loopback bind,
    /// public host or restricted roots). It gives a shell to anyone holding a session token.
    #[arg(long = "enable-terminal", env = "FM_SERVER_ENABLE_TERMINAL")]
    enable_terminal: bool,
}

/// `--credentials` values.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum CredentialsArg {
    Auto,
    Memory,
}

/// Subcommands that run instead of serving requests.
#[derive(Subcommand, Debug)]
enum Command {
    /// Writes the deterministic OpenAPI document to `path` and exits without
    /// binding a port (spec §9).
    ExportOpenapi {
        /// Output file path for the exported OpenAPI document.
        path: PathBuf,
    },
}

/// Resolved TLS material, if direct in-process TLS termination is enabled.
struct TlsPaths {
    cert: PathBuf,
    key: PathBuf,
}

/// Merges the CLI/env layer over an optional config-file layer into a
/// [`ServerConfig`], then validates the loopback/dev-mode invariant.
///
/// Returns the resolved config plus the optional TLS material, since TLS
/// paths aren't part of [`ServerConfig`] (only `main` uses them, to choose
/// between `axum::serve` and `axum_server`'s rustls acceptor).
fn resolve_config(cli: &Cli, file: Option<&ServerFileConfig>) -> (ServerConfig, Option<TlsPaths>) {
    let defaults = ServerConfig::default();

    let bind_address = cli
        .bind
        .or_else(|| file.and_then(|f| f.bind))
        .unwrap_or(defaults.bind_address);
    let port = cli
        .port
        .or_else(|| file.and_then(|f| f.port))
        .unwrap_or(defaults.port);
    let cors_allowed_origins = if !cli.cors_origin.is_empty() {
        cli.cors_origin.clone()
    } else {
        file.and_then(|f| f.cors_origins.clone())
            .unwrap_or(defaults.cors_allowed_origins)
    };
    let roots = if !cli.root.is_empty() {
        cli.root.clone()
    } else {
        file.and_then(|f| f.roots.clone()).unwrap_or(defaults.roots)
    };
    let max_body_bytes = cli
        .max_body_bytes
        .or_else(|| file.and_then(|f| f.max_body_bytes))
        .unwrap_or(defaults.max_body_bytes);
    let max_mutations_per_second = cli
        .max_mutations_per_second
        .or_else(|| file.and_then(|f| f.max_mutations_per_second))
        .unwrap_or(defaults.max_mutations_per_second);

    let public_hosts = if !cli.public_host.is_empty() {
        cli.public_host.clone()
    } else {
        file.and_then(|f| f.public_hosts.clone())
            .unwrap_or(defaults.public_hosts.clone())
    };
    let device_token_days = file
        .and_then(|f| f.device_token_days)
        .unwrap_or(defaults.device_token_days);

    let is_loopback = matches!(
        bind_address,
        IpAddr::V4(addr) if addr.octets()[0] == 127,
    ) || matches!(bind_address, IpAddr::V6(addr) if addr.is_loopback());

    let dev_mode_auth_disabled =
        cli.dev_mode_auth_disabled || file.and_then(|f| f.dev_mode_auth_disabled).unwrap_or(false);
    if dev_mode_auth_disabled && !is_loopback {
        panic!("dev-mode auth disable is not allowed when binding to non-loopback addresses");
    }

    let tls_cert = cli
        .tls_cert
        .clone()
        .or_else(|| file.and_then(|f| f.tls_cert.clone()));
    let tls_key = cli
        .tls_key
        .clone()
        .or_else(|| file.and_then(|f| f.tls_key.clone()));
    let tls = match (tls_cert, tls_key) {
        (Some(cert), Some(key)) => Some(TlsPaths { cert, key }),
        (None, None) => None,
        _ => panic!("--tls-cert and --tls-key must both be set to enable direct TLS termination"),
    };

    // Operator-owned server state, never request data: this is the single
    // principal every semantic-library request is served as (task 0179).
    let semantic_library_tenant_id = file
        .and_then(|f| f.semantic_library_tenant_id.clone())
        .unwrap_or_else(|| defaults.semantic_library_tenant_id.clone());
    let semantic_library_user_id = file
        .and_then(|f| f.semantic_library_user_id.clone())
        .unwrap_or_else(|| defaults.semantic_library_user_id.clone());

    let semantic_desktop_profile = cli
        .semantic_desktop_profile
        .clone()
        .or_else(|| file.and_then(|f| f.semantic_desktop_profile.clone()));

    let config = ServerConfig {
        bind_address,
        port,
        cors_allowed_origins,
        public_hosts,
        device_token_days,
        credential_storage: match cli.credentials {
            CredentialsArg::Auto => fm_server::credentials::CredentialStorage::Auto,
            CredentialsArg::Memory => fm_server::credentials::CredentialStorage::Memory,
        },
        max_body_bytes,
        max_mutations_per_second,
        roots,
        dev_mode_auth_disabled,
        tls_enabled: tls.is_some(),
        semantic_library_tenant_id,
        semantic_library_user_id,
        semantic_desktop_profile,
        enable_terminal: cli.enable_terminal
            || file.and_then(|f| f.enable_terminal).unwrap_or(false),
        ..defaults
    };
    if let Err(error) = config.semantic_desktop_attachment() {
        panic!("{error}");
    }
    (config, tls)
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(error) = fm_server::credentials::hide_passphrase(cli.passphrase_from_stdin) {
        panic!("could not take the credential passphrase out of the environment: {error}");
    }

    if let Some(Command::ExportOpenapi { path }) = &cli.command {
        let export_path = path.clone();
        let result = std::thread::Builder::new()
            .name("openapi-export".to_owned())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || fm_server::openapi_export::write_to_file(&export_path))
            .expect("failed to start OpenAPI export worker")
            .join()
            .expect("OpenAPI export worker panicked");
        result.unwrap_or_else(|err| {
            panic!(
                "failed to export OpenAPI document to {}: {err}",
                path.display()
            )
        });
        println!("wrote OpenAPI document to {}", path.display());
        return;
    }

    if let Ok(executable) = std::env::current_exe()
        && let Some(root) =
            fm_application::data_dirs::detect_portable_root(cli.data_dir.clone(), &executable)
    {
        fm_application::data_dirs::use_portable_root(root);
    }

    init_tracing();

    if fm_application::data_dirs::portable_root().is_none()
        && let Err(error) = fm_application::app_data::remove_legacy_data(
            &fm_application::app_data::DataBases::platform(),
        )
    {
        tracing::warn!(%error, "could not fully clean up legacy fm data directories");
    }

    let file_config = cli.config.as_deref().map(|path| {
        ServerFileConfig::load(path).unwrap_or_else(|err| {
            panic!("failed to load server config file: {err}");
        })
    });
    let (mut config, tls) = resolve_config(&cli, file_config.as_ref());
    // The secret and the device list live beside the settings, owner-only, so paired browsers
    // keep working across restarts (task 0521).
    config.session_secret = fm_server::config::SessionSecret::load_or_create(
        &config.settings_directory.join("server-session.key"),
    );
    config.device_store_path = Some(config.settings_directory.join("paired-devices.json"));
    let service = fm_server::build_service(&config);
    if cli.enable_discovery {
        service.allow_network_discovery();
    }
    let sessions = std::sync::Arc::new(fm_server::auth::session_manager_for(&config));
    let router = fm_server::build_router_with_auth(
        &config,
        std::sync::Arc::clone(&service),
        fm_server::DevelopmentSession::new(),
        std::sync::Arc::clone(&sessions),
    );

    let is_loopback = matches!(
        config.bind_address,
        IpAddr::V4(addr) if addr.octets()[0] == 127,
    ) || matches!(config.bind_address, IpAddr::V6(addr) if addr.is_loopback());

    if !is_loopback {
        tracing::warn!(
            bind = %config.bind_address,
            "binding to non-loopback address; ensure TLS and authentication are configured"
        );
    }

    if config.dev_mode_auth_disabled {
        tracing::warn!("DEVELOPMENT MODE: authentication disabled; do not use in production");
    } else {
        let code = sessions.begin_pairing();
        println!(
            "fm-server pairing code (valid 10 minutes, works once): {code}\n\
             Enter it in the browser, or POST it to /api/v1/auth/pair with a device name."
        );
    }

    if config.terminal_enabled() {
        tracing::warn!(
            "the terminal is enabled: anyone holding a session token has a shell on this machine"
        );
    }

    if config.roots.is_empty() {
        tracing::warn!("no accessible roots configured; server can access entire filesystem");
    }

    if let Ok(Some(attachment)) = config.semantic_desktop_attachment() {
        tracing::warn!(
            profile = %attachment.profile_directory.display(),
            "attached read-only to the desktop semantic library; semantic features need the \
             desktop app running"
        );
    }

    tracing::info!(
        bind = %config.bind_address,
        port = config.port,
        loopback_only = is_loopback,
        auth_required = !config.dev_mode_auth_disabled,
        num_roots = config.roots.len(),
        tls_enabled = tls.is_some(),
        "starting fm-server"
    );

    let serve = async {
        match tls {
            Some(TlsPaths { cert, key }) => {
                let tls_config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key)
                    .await
                    .unwrap_or_else(|err| panic!("failed to load TLS material: {err}"));
                let addr = std::net::SocketAddr::from((config.bind_address, config.port));
                axum_server::bind_rustls(addr, tls_config)
                    .serve(router.into_make_service())
                    .await
                    .expect("fm-server exited unexpectedly");
            }
            None => {
                let listener = TcpListener::bind((config.bind_address, config.port))
                    .await
                    .expect("failed to bind fm-server listener");
                axum::serve(listener, router)
                    .await
                    .expect("fm-server exited unexpectedly");
            }
        }
    };
    // Ctrl-C and SIGTERM end the server. The tool servers it started (MCP children) are stopped
    // first, so none is left running after it.
    tokio::select! {
        () = serve => {}
        () = shutdown_signal() => tracing::info!("shutting down"),
    }
    service.release_version_resources();
    // Bounded, and a second Ctrl-C ends it at once: a server that will not stop must not keep the
    // process from exiting.
    tokio::select! {
        _ = tokio::time::timeout(std::time::Duration::from_secs(10), service.shutdown_mcp()) => {}
        () = shutdown_signal() => tracing::warn!("stopping without waiting for the tool servers"),
    }
}

/// Resolves on Ctrl-C or, on Unix, SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

/// Initialises structured tracing.
///
/// - `RUST_LOG` controls the level filter (default: `info,notify::poll=error`).
/// - `FM_LOG_FORMAT` controls the output format: `compact` (default), `pretty`, or `json`.
/// - `FM_LOG_FILE` redirects output to a rolling daily log file at the given path prefix (spec §30).
fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,notify::poll=error"));

    let format = std::env::var("FM_LOG_FORMAT").unwrap_or_default();
    let log_file = std::env::var("FM_LOG_FILE").ok();

    match log_file {
        Some(path) => {
            let dir = std::path::Path::new(&path)
                .parent()
                .unwrap_or(std::path::Path::new("."));
            let prefix = std::path::Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("fm-server");
            let file_appender = tracing_appender::rolling::daily(dir, prefix);
            let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
            // _guard must live for the program's lifetime; leak it intentionally.
            std::mem::forget(_guard);
            tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer().with_writer(non_blocking))
                .init();
        }
        None => match format.as_str() {
            "pretty" => tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer().pretty())
                .init(),
            _ => tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer().compact())
                .init(),
        },
    }
}
