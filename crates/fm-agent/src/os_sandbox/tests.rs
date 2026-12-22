use super::*;

fn profile(workspace: &Path, temp: &Path, denied: &Path, network: bool) -> SandboxProfile {
    SandboxProfile {
        writable: vec![workspace.to_path_buf(), temp.to_path_buf()],
        denied: vec![denied.to_path_buf()],
        network,
    }
}

#[test]
fn the_seatbelt_profile_names_what_may_be_written_and_what_is_hidden() {
    let text = seatbelt_profile(&SandboxProfile {
        writable: vec![PathBuf::from("/work/a \"b\"")],
        denied: vec![PathBuf::from("/home/me/.ssh")],
        network: false,
    });
    assert!(text.contains("(deny default)"));
    assert!(
        text.contains(r#"(allow file-write* (subpath "/work/a \"b\""))"#),
        "{text}"
    );
    assert!(text.contains(r#"(deny file-read* file-write* (subpath "/home/me/.ssh"))"#));
    assert!(!text.contains("(allow network*)"));
    // The denial comes after the allowances, which it overrides.
    assert!(text.rfind("(deny file-read*").unwrap() > text.rfind("(allow file-write*").unwrap());

    let online = seatbelt_profile(&SandboxProfile {
        writable: Vec::new(),
        denied: Vec::new(),
        network: true,
    });
    assert!(online.contains("(allow network*)"));
}

#[test]
fn bubblewrap_binds_the_workspace_hides_credentials_and_cuts_the_network() {
    let home = tempfile::tempdir().unwrap();
    let ssh = home.path().join(".ssh");
    std::fs::create_dir(&ssh).unwrap();
    let mut command = Command::new("/bin/sh");
    command.arg("-lc").arg("make test");
    let args: Vec<String> = bubblewrap_args(
        &profile(Path::new("/work"), Path::new("/tmp"), &ssh, false),
        &command,
    )
    .iter()
    .map(|argument| argument.to_string_lossy().into_owned())
    .collect();
    let joined = args.join(" ");
    assert!(
        joined.starts_with("--ro-bind / / --dev /dev --proc /proc"),
        "{joined}"
    );
    assert!(joined.contains("--bind /work /work"));
    assert!(joined.contains(&format!(
        "--tmpfs {}",
        ssh.canonicalize().unwrap().display()
    )));
    assert!(joined.contains("--unshare-net"));
    assert!(joined.ends_with("-- /bin/sh -lc make test"), "{joined}");

    let online = bubblewrap_args(
        &profile(Path::new("/work"), Path::new("/tmp"), &ssh, true),
        &command,
    );
    assert!(!online.iter().any(|argument| argument == "--unshare-net"));
}

#[test]
fn without_a_mechanism_the_reason_comes_back() {
    let command = Command::new("/bin/sh");
    let profile = profile(Path::new("/w"), Path::new("/t"), Path::new("/d"), false);
    assert_eq!(
        wrap(
            &profile,
            &command,
            &Mechanism::Unavailable("no sandbox here")
        )
        .err(),
        Some("no sandbox here")
    );
}

/// Runs `line` under the sandbox of this computer and returns its output and success, or `None`
/// when this computer has no sandbox (the test then proves nothing and says so).
#[cfg(unix)]
fn run_sandboxed(profile: &SandboxProfile, line: &str) -> Option<(String, bool)> {
    let mechanism = mechanism();
    if !mechanism.is_available() {
        // CI sets this where a sandbox must work, so that a skipped test cannot pass for a run.
        assert!(
            std::env::var_os("SENDRIL_REQUIRE_SANDBOX").is_none(),
            "no sandbox on this computer: {mechanism:?}"
        );
        eprintln!("no sandbox on this computer: {mechanism:?}");
        return None;
    }
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(line);
    let output = wrap(profile, &shell, mechanism).ok()?.output().ok()?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Some((text, output.status.success()))
}

#[cfg(unix)]
#[test]
fn a_sandboxed_command_writes_in_the_workspace_but_not_outside_it() {
    let workspace = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret = tempfile::tempdir().unwrap();
    // The temp folder of the profile is another one, so the outside folder is really outside.
    let temp = tempfile::tempdir().unwrap();
    let profile = profile(workspace.path(), temp.path(), secret.path(), false);

    let inside = workspace.path().join("made.txt");
    let Some((_, ok)) = run_sandboxed(&profile, &format!("echo hi > '{}'", inside.display()))
    else {
        return;
    };
    assert!(ok && inside.is_file(), "the workspace is writable");

    let elsewhere = outside.path().join("nope.txt");
    let (_, ok) = run_sandboxed(&profile, &format!("echo hi > '{}'", elsewhere.display())).unwrap();
    assert!(
        !ok && !elsewhere.exists(),
        "a write outside the workspace is refused"
    );
}

#[cfg(unix)]
#[test]
fn a_sandboxed_command_cannot_read_a_credential_folder() {
    let workspace = tempfile::tempdir().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let secret = tempfile::tempdir().unwrap();
    std::fs::write(secret.path().join("id_ed25519"), "private").unwrap();
    let profile = profile(workspace.path(), temp.path(), secret.path(), false);
    let line = format!("cat '{}'", secret.path().join("id_ed25519").display());
    let Some((text, ok)) = run_sandboxed(&profile, &line) else {
        return;
    };
    assert!(!ok, "{text}");
    assert!(!text.contains("private"), "{text}");
}

#[cfg(unix)]
#[test]
fn a_sandboxed_command_has_no_network_unless_the_profile_allows_it() {
    let workspace = tempfile::tempdir().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let secret = tempfile::tempdir().unwrap();
    // Something is listening, so a connection that fails was refused by the sandbox.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // `/dev/tcp` is bash's own, so no network tool has to be installed.
    let line = format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}'");

    let online = profile(workspace.path(), temp.path(), secret.path(), true);
    let Some((text, connected)) = run_sandboxed(&online, &line) else {
        return;
    };
    assert!(
        connected,
        "the connection works with the network on: {text}"
    );

    let offline = profile(workspace.path(), temp.path(), secret.path(), false);
    let (text, connected) = run_sandboxed(&offline, &line).unwrap();
    assert!(!connected, "the sandbox refuses the network: {text}");
}

#[test]
fn a_refusal_by_the_sandbox_gets_a_hint_and_other_failures_do_not() {
    assert!(refusal_hint("touch: /etc/x: Operation not permitted").contains("`unsandboxed`"));
    assert!(refusal_hint("curl: Could not resolve host: x").contains("`network`"));
    assert_eq!(refusal_hint("make: *** No rule to make target"), "");
}

#[cfg(windows)]
#[test]
fn windows_says_it_has_no_sandbox() {
    assert!(!mechanism().is_available(), "{:?}", mechanism());
}
