//! The embedded terminal's sessions (tasks 0126, 0105, 0333, 0515): a local PTY or a remote SSH
//! shell per location, with no knowledge of the host that shows it. The desktop app sends events
//! over a Tauri channel, `fm-server` over a WebSocket.

mod registry;
mod session;
mod shell_integration;

pub use registry::{
    OpenTerminal, TerminalAttachment, TerminalError, TerminalEvent, TerminalLimits,
    TerminalRegistry, TerminalSink, TerminalSize, default_shell_name, shell_name_from,
};
pub use shell_integration::wrapper_dir;
