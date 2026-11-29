//! The stdio transport: the server is a child process that reads JSON-RPC messages, one per line,
//! from its standard input and writes them to its standard output. The child is killed when the
//! transport is closed or dropped.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

use crate::error::McpError;
use crate::jsonrpc::{self, Incoming};
use crate::transport::Transport;

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, McpError>>>>>;

/// How to start a server.
#[derive(Clone, PartialEq, Eq)]
pub struct StdioConfig {
    /// The program to run.
    pub command: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Environment values added to the child's environment; secrets are resolved by the host.
    pub env: Vec<(String, String)>,
    /// The folder to start in, when not this process's.
    pub cwd: Option<PathBuf>,
}

impl std::fmt::Debug for StdioConfig {
    /// Shows the names of the environment values, never the values: they are secrets.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StdioConfig")
            .field("command", &self.command)
            .field("args", &self.args)
            .field(
                "env",
                &self.env.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            )
            .field("cwd", &self.cwd)
            .finish()
    }
}

/// A server running as a child process.
pub struct StdioTransport {
    next_id: AtomicU64,
    writer: tokio::sync::Mutex<Option<ChildStdin>>,
    pending: Pending,
    notifications: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
    alive: Arc<AtomicBool>,
    child: tokio::sync::Mutex<Child>,
    pid: Option<u32>,
}

impl StdioTransport {
    /// Starts the server.
    ///
    /// # Errors
    ///
    /// [`McpError::Connect`] when the program cannot be started.
    pub fn spawn(config: &StdioConfig) -> Result<Self, McpError> {
        let mut command = Command::new(&config.command);
        command
            .args(&config.args)
            .envs(config.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(cwd) = &config.cwd {
            command.current_dir(cwd);
        }
        let mut child = command
            .spawn()
            .map_err(|error| McpError::Connect(error.to_string()))?;
        let pid = child.id();
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(McpError::Connect("the server has no pipes".to_owned()));
        };
        let pending: Pending = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (notify, notifications) = mpsc::unbounded_channel();
        let writer = tokio::sync::Mutex::new(Some(stdin));
        let transport = Self {
            next_id: AtomicU64::new(1),
            writer,
            pending: Arc::clone(&pending),
            notifications: Mutex::new(Some(notifications)),
            alive: Arc::clone(&alive),
            child: tokio::sync::Mutex::new(child),
            pid,
        };
        tokio::spawn(read_loop(stdout, pending, alive, notify));
        Ok(transport)
    }

    /// The child's process id, while it runs.
    pub fn process_id(&self) -> Option<u32> {
        self.pid
    }

    async fn send(&self, message: &Value) -> Result<(), McpError> {
        let mut line = message.to_string();
        line.push('\n');
        let mut writer = self.writer.lock().await;
        let stdin = writer.as_mut().ok_or(McpError::Closed)?;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|_| McpError::Closed)?;
        stdin.flush().await.map_err(|_| McpError::Closed)
    }
}

/// Reads the server's lines until it ends, answering what it asks and passing on the rest.
async fn read_loop(
    stdout: tokio::process::ChildStdout,
    pending: Pending,
    alive: Arc<AtomicBool>,
    notify: mpsc::UnboundedSender<String>,
) {
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match jsonrpc::classify(&message) {
            Some(Incoming::Response(id, result)) => {
                let waiting = pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&id);
                if let Some(waiting) = waiting {
                    let _ = waiting.send(result);
                }
            }
            Some(Incoming::Notification(method)) => {
                let _ = notify.send(method);
            }
            // The server's requests (`ping`, `roots/list`, ...) are not supported here.
            Some(Incoming::ServerRequest(..)) | None => {}
        }
    }
    alive.store(false, Ordering::SeqCst);
    // Whoever still waits learns the connection ended.
    for (_, waiting) in pending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain()
    {
        let _ = waiting.send(Err(McpError::Closed));
    }
}

#[async_trait]
impl Transport for StdioTransport {
    async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        if !self.is_alive() {
            return Err(McpError::Closed);
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (answer, receiver) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, answer);
        if let Err(error) = self.send(&jsonrpc::request(id, method, params)).await {
            self.pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&id);
            return Err(error);
        }
        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(McpError::Closed),
            Err(_) => {
                self.pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&id);
                Err(McpError::Timeout)
            }
        }
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
        self.send(&jsonrpc::notification(method, params)).await
    }

    fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<String>> {
        self.notifications
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    async fn close(&self) {
        self.alive.store(false, Ordering::SeqCst);
        // Closing the pipe asks the server to stop; the kill makes sure it does.
        self.writer.lock().await.take();
        let _ = self.child.lock().await.kill().await;
    }
}
