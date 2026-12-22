//! Stopping a command with everything it started. A shell that is killed leaves its children
//! running, holding the pipes its output is read from.

use std::process::{Command, Stdio};

/// Kills the process `pid` and what it started. On Unix `pid` must lead a process group of its
/// own (`CommandExt::process_group(0)`); on Windows the tree below it is ended.
pub fn kill_process_tree(pid: u32) {
    let mut kill = if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &pid.to_string()]);
        command
    } else {
        let mut command = Command::new("kill");
        // A negative id names the group.
        command.args(["-KILL", "--", &format!("-{pid}")]);
        command
    };
    // Nothing to do when it has ended already.
    let _ = kill
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
