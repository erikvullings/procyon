//! Running one fixed command on the server over an SSH `exec` channel (task 0506).
//!
//! Callers pass a complete command string they built from fixed templates with quoted arguments
//! (see `fm-vfs-sftp`'s `remote_exec`); this module only moves bytes. A command is bounded by a
//! timeout and an output cap, and dropping or cancelling it closes the channel, which makes the
//! server stop the process.

use std::time::Duration;

use russh::client::Msg;
use russh::{Channel, ChannelMsg};
use tokio_util::sync::CancellationToken;

use crate::error::SshError;

/// Bounds for one command.
#[derive(Debug, Clone, Copy)]
pub struct ExecLimits {
    /// The command is stopped (its channel closed) when it runs longer than this.
    pub timeout: Duration,
    /// More standard output than this is an error rather than an unbounded buffer.
    pub max_output_bytes: usize,
}

impl Default for ExecLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            max_output_bytes: 8 * 1024 * 1024,
        }
    }
}

/// What a finished command left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    /// Standard output.
    pub stdout: Vec<u8>,
    /// Standard error, capped like the output.
    pub stderr: Vec<u8>,
    /// The exit status; `None` when the server closed the channel without reporting one.
    pub exit_status: Option<u32>,
}

impl ExecOutput {
    /// Whether the command exited with status 0.
    #[must_use]
    pub fn success(&self) -> bool {
        self.exit_status == Some(0)
    }
}

/// One piece of a running command's output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecEvent {
    /// Bytes of standard output.
    Stdout(Vec<u8>),
    /// Bytes of standard error.
    Stderr(Vec<u8>),
    /// The command exited with this status.
    Exit(u32),
}

/// A running command whose output is read as it arrives. Dropping it closes the channel.
#[derive(Debug)]
pub struct ExecStream {
    channel: Channel<Msg>,
}

impl ExecStream {
    pub(crate) fn new(channel: Channel<Msg>) -> Self {
        Self { channel }
    }

    /// The next event, or `None` once the channel is closed.
    pub async fn next(&mut self) -> Option<ExecEvent> {
        loop {
            match self.channel.wait().await? {
                ChannelMsg::Data { data } => return Some(ExecEvent::Stdout(data.to_vec())),
                ChannelMsg::ExtendedData { data, .. } => {
                    return Some(ExecEvent::Stderr(data.to_vec()));
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    return Some(ExecEvent::Exit(exit_status));
                }
                ChannelMsg::Close => return None,
                _ => {}
            }
        }
    }
}

/// Reads `stream` to the end within `limits`, stopping early when `cancellation` fires.
pub(crate) async fn collect(
    mut stream: ExecStream,
    limits: ExecLimits,
    cancellation: &CancellationToken,
) -> Result<ExecOutput, SshError> {
    let work = async {
        let mut output = ExecOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_status: None,
        };
        while let Some(event) = stream.next().await {
            match event {
                ExecEvent::Stdout(bytes) => {
                    if output.stdout.len() + bytes.len() > limits.max_output_bytes {
                        return Err(SshError::Session(
                            "the command's output is larger than allowed".to_owned(),
                        ));
                    }
                    output.stdout.extend_from_slice(&bytes);
                }
                ExecEvent::Stderr(bytes) => {
                    let room = limits.max_output_bytes.saturating_sub(output.stderr.len());
                    output
                        .stderr
                        .extend_from_slice(&bytes[..bytes.len().min(room)]);
                }
                ExecEvent::Exit(status) => output.exit_status = Some(status),
            }
        }
        Ok(output)
    };
    tokio::select! {
        result = tokio::time::timeout(limits.timeout, work) => result
            .map_err(|_| SshError::Session("the command timed out".to_owned()))?,
        () = cancellation.cancelled() => Err(SshError::Session("the command was cancelled".to_owned())),
    }
}
