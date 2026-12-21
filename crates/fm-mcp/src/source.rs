//! One MCP server kept connected and offered to the agent harness as a [`ToolSource`]: it connects,
//! registers its tools, refreshes them when the server says they changed, and reconnects with a
//! bounded backoff when the connection drops. After too many failures the source is marked
//! unavailable and retired; nothing keeps retrying.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sendril_agent::{SourceError, SourceRegistry, SourceTool, ToolSource};
use serde_json::Value;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::client::{ClientOptions, Era, McpClient, Setup};
use crate::error::McpError;
use crate::input::InputHandler;
use crate::transport::Transport;

/// Makes a fresh transport for one connection attempt; resolves secrets and starts the process.
pub type TransportFactory = Arc<
    dyn Fn() -> Pin<Box<dyn Future<Output = Result<Arc<dyn Transport>, McpError>> + Send>>
        + Send
        + Sync,
>;

/// How a source reconnects and waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// Connection attempts after a failure or a drop before the source is given up.
    pub max_reconnects: u32,
    /// The wait before the first reconnect; it doubles each time.
    pub backoff: Duration,
    /// Timeouts of the client.
    pub client: ClientOptions,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            max_reconnects: 3,
            backoff: Duration::from_secs(1),
            client: ClientOptions::default(),
        }
    }
}

/// Where a source stands, for the settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceStatus {
    /// Connecting for the first time.
    Connecting,
    /// Connected, with this many tools.
    Connected {
        /// How many tools the server offers.
        tools: usize,
    },
    /// The connection dropped; this is the reconnect attempt under way.
    Reconnecting {
        /// The attempt, counted from 1.
        attempt: u32,
    },
    /// Given up after the bounded number of tries; the source offers no tools.
    Unavailable {
        /// The last failure.
        reason: String,
    },
    /// Stopped by the person (disabled) or by the app closing.
    Stopped,
}

/// The tool source of one server: its calls go to the current connection.
struct McpSource {
    name: String,
    trusted: bool,
    client: Mutex<Option<Arc<McpClient>>>,
}

impl McpSource {
    fn current(&self) -> Option<Arc<McpClient>> {
        self.client
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn set(&self, client: Option<Arc<McpClient>>) {
        *self
            .client
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = client;
    }
}

#[async_trait]
impl ToolSource for McpSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn trusted(&self) -> bool {
        self.trusted
    }

    fn is_alive(&self) -> bool {
        self.current().is_some_and(|client| client.is_alive())
    }

    async fn call(&self, tool: &str, arguments: Value) -> Result<String, SourceError> {
        let client = self.current().ok_or(SourceError::Gone)?;
        client
            .call_tool(tool, arguments)
            .await
            .map(|outcome| outcome.text)
            .map_err(|error| match error {
                McpError::Closed => SourceError::Gone,
                McpError::Timeout => SourceError::TimedOut,
                other => SourceError::Failed(other.to_string()),
            })
    }
}

/// A running source. Dropping it does not stop it: call [`shutdown`](Self::shutdown).
pub struct McpHandle {
    name: String,
    status: watch::Receiver<SourceStatus>,
    task: JoinHandle<()>,
    source: Arc<McpSource>,
    registry: Arc<SourceRegistry>,
}

impl McpHandle {
    /// Where the source stands now.
    pub fn status(&self) -> SourceStatus {
        self.status.borrow().clone()
    }

    /// A receiver that wakes when the status changes.
    pub fn watch(&self) -> watch::Receiver<SourceStatus> {
        self.status.clone()
    }

    /// Stops the source: its tools are retired and its connection (a child process) is closed.
    pub async fn shutdown(self) {
        self.task.abort();
        self.registry.retire(&self.name);
        if let Some(client) = self.source.current() {
            client.close().await;
        }
        self.source.set(None);
    }
}

/// Starts keeping the server `name` connected, offering its tools through `registry`.
pub fn spawn_source(
    name: &str,
    trusted: bool,
    factory: TransportFactory,
    registry: Arc<SourceRegistry>,
    policy: Policy,
) -> McpHandle {
    spawn_source_with_input(name, trusted, factory, registry, policy, None)
}

/// [`spawn_source`] with a host that answers the server's requests for input (elicitation,
/// sampling, roots).
pub fn spawn_source_with_input(
    name: &str,
    trusted: bool,
    factory: TransportFactory,
    registry: Arc<SourceRegistry>,
    policy: Policy,
    input: Option<Arc<dyn InputHandler>>,
) -> McpHandle {
    let (status_tx, status) = watch::channel(SourceStatus::Connecting);
    let source = Arc::new(McpSource {
        name: name.to_owned(),
        trusted,
        client: Mutex::new(None),
    });
    let task = tokio::spawn(supervise(
        Arc::clone(&source),
        factory,
        Arc::clone(&registry),
        policy,
        input,
        status_tx,
    ));
    McpHandle {
        name: name.to_owned(),
        status,
        task,
        source,
        registry,
    }
}

async fn connect(
    factory: &TransportFactory,
    policy: &Policy,
    setup: Setup,
) -> Result<(Arc<McpClient>, Vec<SourceTool>), McpError> {
    let transport = factory().await?;
    let client = match McpClient::connect_with(Arc::clone(&transport), policy.client, setup).await {
        Ok(client) => Arc::new(client),
        Err(error) => {
            transport.close().await;
            return Err(error);
        }
    };
    match client.list_tools().await {
        Ok(tools) => Ok((client, tools.into_iter().map(SourceTool::from).collect())),
        Err(error) => {
            client.close().await;
            Err(error)
        }
    }
}

async fn supervise(
    source: Arc<McpSource>,
    factory: TransportFactory,
    registry: Arc<SourceRegistry>,
    policy: Policy,
    input: Option<Arc<dyn InputHandler>>,
    status: watch::Sender<SourceStatus>,
) {
    let name = source.name.clone();
    let mut failures: u32 = 0;
    let mut first = true;
    // How the server was spoken to last time: asked about once, not on every reconnect (a server
    // with a handshake that stays silent on an unknown request would cost the probe's wait each
    // time). A connection that fails with the era assumed is probed afresh on the next try.
    let mut era: Option<Era> = None;
    loop {
        if failures > policy.max_reconnects {
            return;
        }
        let setup = Setup {
            era,
            input: input.clone(),
            listen: true,
            ..Setup::default()
        };
        match connect(&factory, &policy, setup).await {
            Ok((client, tools)) => {
                era = Some(client.era());
                let count = tools.len();
                source.set(Some(Arc::clone(&client)));
                let generation = if first {
                    registry.register(Arc::clone(&source) as Arc<dyn ToolSource>, tools)
                } else {
                    registry.replace(Arc::clone(&source) as Arc<dyn ToolSource>, tools)
                };
                first = false;
                let Ok(generation) = generation else {
                    client.close().await;
                    let _ = status.send(SourceStatus::Unavailable {
                        reason: "the source could not be registered".to_owned(),
                    });
                    return;
                };
                let _ = status.send(SourceStatus::Connected { tools: count });
                follow(&client, &name, generation, &registry, &status).await;
                client.close().await;
                source.set(None);
                // The drop is the first failure of this run: wait, then reconnect.
                failures = 1;
            }
            Err(error) => {
                era = None;
                failures += 1;
                if failures > policy.max_reconnects {
                    registry.retire(&name);
                    let _ = status.send(SourceStatus::Unavailable {
                        reason: error.to_string(),
                    });
                    return;
                }
            }
        }
        let _ = status.send(SourceStatus::Reconnecting { attempt: failures });
        let wait = policy
            .backoff
            .saturating_mul(2u32.saturating_pow(failures.saturating_sub(1)));
        tokio::time::sleep(wait).await;
    }
}

/// Asks for the tools again and hands them to the registry.
async fn refresh(
    client: &McpClient,
    name: &str,
    generation: sendril_agent::Generation,
    registry: &SourceRegistry,
    status: &watch::Sender<SourceStatus>,
) {
    if let Ok(tools) = client.list_tools().await {
        let tools: Vec<SourceTool> = tools.into_iter().map(SourceTool::from).collect();
        let count = tools.len();
        if registry.refresh(name, generation, tools) == sendril_agent::Refresh::Applied {
            let _ = status.send(SourceStatus::Connected { tools: count });
        }
    }
}

/// Refreshes the tools when the server says they changed (or, on a stateless connection that gets
/// no such message, when its tool list goes stale), until the connection ends.
async fn follow(
    client: &McpClient,
    name: &str,
    generation: sendril_agent::Generation,
    registry: &SourceRegistry,
    status: &watch::Sender<SourceStatus>,
) {
    let Some(mut notifications) = client.take_notifications() else {
        return;
    };
    let mut last_refresh = tokio::time::Instant::now();
    loop {
        tokio::select! {
            notification = notifications.recv() => {
                let Some(notification) = notification else { return };
                client.observe(&notification);
                if notification.method == "notifications/tools/list_changed" {
                    refresh(client, name, generation, registry, status).await;
                    last_refresh = tokio::time::Instant::now();
                }
            }
            () = tokio::time::sleep(Duration::from_millis(500)) => {
                if !client.is_alive() {
                    return;
                }
                if client.refresh_interval().is_some_and(|every| last_refresh.elapsed() >= every) {
                    refresh(client, name, generation, registry, status).await;
                    last_refresh = tokio::time::Instant::now();
                }
            }
        }
    }
}
