//! The running server's environment must not show the credential passphrase (task 0522).

use std::io::{BufRead as _, BufReader};
use std::process::{Command, Stdio};

#[test]
fn a_running_server_no_longer_has_the_passphrase_in_its_environment() {
    let data = tempfile::tempdir().expect("temp directory");
    let mut server = Command::new(env!("CARGO_BIN_EXE_fm-server"))
        .args(["--port", "0", "--data-dir"])
        .arg(data.path())
        .env("FM_CREDENTIALS_PASSPHRASE", "correct horse battery staple")
        .env("PROCYON_MARKER", "visible")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the server starts");
    let stdout = BufReader::new(server.stdout.take().expect("piped output"));
    let started = stdout
        .lines()
        .map_while(Result::ok)
        .any(|line| line.contains("pairing code"));

    // Same process id after the restart, so this is the process that serves.
    let shown = Command::new("ps")
        .args(["eww", "-o", "command=", "-p", &server.id().to_string()])
        .output()
        .expect("ps runs");
    let _ = server.kill();
    let _ = server.wait();

    let shown = String::from_utf8_lossy(&shown.stdout);
    assert!(started, "the server came up");
    assert!(
        shown.contains("PROCYON_MARKER=visible"),
        "ps shows the environment"
    );
    assert!(
        !shown.contains("correct horse"),
        "the passphrase is still visible"
    );
    assert!(
        has_credential_file(data.path()),
        "the encrypted credential file was opened with it"
    );
}

fn has_credential_file(folder: &std::path::Path) -> bool {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("credentials.enc")
                || has_credential_file(&entry.path())
        })
}
