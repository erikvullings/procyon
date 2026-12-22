//! The AppContainer sandbox against the real system, through the program that is its helper.
#![cfg(windows)]

use std::path::Path;
use std::process::{Command, Output};

/// Runs `line` in the sandbox with `workspace` to work in.
fn sandboxed(workspace: &Path, line: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sendril"))
        .arg("__sendril-sandbox")
        .arg("--write")
        .arg(workspace)
        .arg("--write")
        .arg(std::env::temp_dir())
        .args(["--", "cmd", "/C", line])
        .current_dir(workspace)
        .output()
        .expect("the helper runs")
}

#[test]
fn a_command_writes_in_its_workspace_and_temp_folder_only() {
    let workspace = tempfile::tempdir().expect("workspace");
    let outside = tempfile::tempdir().expect("outside");
    let secret = outside.path().join("secret.txt");
    std::fs::write(&secret, "PRIVATE").expect("secret");

    let inside = sandboxed(
        workspace.path(),
        "echo \"a b\"> made.txt && echo t> \"%TEMP%\\t.txt\" && type made.txt",
    );
    assert!(inside.status.success(), "{inside:?}");
    assert!(workspace.path().join("made.txt").is_file());
    assert!(String::from_utf8_lossy(&inside.stdout).contains("\"a b\""));

    let written = outside.path().join("new.txt");
    let escape = sandboxed(
        workspace.path(),
        &format!("echo x> \"{}\"", written.display()),
    );
    assert!(!escape.status.success(), "{escape:?}");
    assert!(!written.exists());

    let read = sandboxed(workspace.path(), &format!("type \"{}\"", secret.display()));
    assert!(!read.status.success(), "{read:?}");
    assert!(!String::from_utf8_lossy(&read.stdout).contains("PRIVATE"));
}

#[test]
fn the_network_is_off_and_the_exit_code_comes_back() {
    let workspace = tempfile::tempdir().expect("workspace");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("address").port();
    let called = sandboxed(
        workspace.path(),
        &format!("curl.exe -s -m 5 http://127.0.0.1:{port}/"),
    );
    listener.set_nonblocking(true).expect("nonblocking");
    assert!(!called.status.success(), "{called:?}");
    assert!(listener.accept().is_err(), "the command reached the server");

    let exit = sandboxed(workspace.path(), "exit 7");
    assert_eq!(exit.status.code(), Some(7), "{exit:?}");
}

#[test]
fn a_workspace_holding_credentials_is_refused_however_it_is_written() {
    let home = tempfile::tempdir().expect("home");
    let secrets = home.path().join(".ssh");
    std::fs::create_dir(&secrets).expect(".ssh");
    let verbatim = home.path().canonicalize().expect("canonical");
    let refused = Command::new(env!("CARGO_BIN_EXE_sendril"))
        .arg("__sendril-sandbox")
        .arg("--write")
        .arg(&verbatim)
        .arg("--deny")
        .arg(&secrets)
        .args(["--", "cmd", "/C", "echo ran"])
        .output()
        .expect("the helper runs");
    assert_eq!(refused.status.code(), Some(126), "{refused:?}");
    assert!(!String::from_utf8_lossy(&refused.stdout).contains("ran"));
}
