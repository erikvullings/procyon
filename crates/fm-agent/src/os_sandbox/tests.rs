use super::*;

fn profile(workspace: &Path, temp: &Path, denied: &Path, network: bool) -> SandboxProfile {
    SandboxProfile {
        writable: vec![workspace.to_path_buf(), temp.to_path_buf()],
        denied: vec![denied.to_path_buf()],
        secrets_in: Vec::new(),
        network,
    }
}

#[test]
fn the_seatbelt_profile_names_what_may_be_written_and_what_is_hidden() {
    let text = seatbelt_profile(&SandboxProfile {
        writable: vec![PathBuf::from("/work/a \"b\"")],
        denied: vec![PathBuf::from("/home/me/.ssh")],
        secrets_in: Vec::new(),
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
        secrets_in: Vec::new(),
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

#[test]
fn secret_files_are_hidden_by_name_from_a_command() {
    let text = seatbelt_profile(&SandboxProfile {
        writable: vec![PathBuf::from("/work")],
        denied: Vec::new(),
        secrets_in: vec![PathBuf::from("/work")],
        network: false,
    });
    let deny = text
        .find("(deny file-read-data file-write* file-link")
        .unwrap();
    let template = text.find("(allow file-read-data").unwrap();
    assert!(template > deny, "{text}");
    assert!(text.contains(r"\.[eE][nN][vV]"), "{text}");

    let folder = tempfile::tempdir().unwrap();
    let nested = folder.path().join("app");
    std::fs::create_dir_all(nested.join("node_modules")).unwrap();
    for file in [
        "app/.env",
        "app/.env.example",
        "app/main.rs",
        "app/node_modules/x.pem",
    ] {
        std::fs::write(folder.path().join(file), "x").unwrap();
    }
    let mut hidden = profile(
        Path::new("/work"),
        Path::new("/tmp"),
        Path::new("/none"),
        false,
    );
    hidden.secrets_in = vec![folder.path().to_path_buf()];
    let args = bubblewrap_args(&hidden, &Command::new("/bin/sh"));
    let masked: Vec<PathBuf> = args
        .windows(2)
        .filter(|pair| pair[0] == "/dev/null")
        .map(|pair| PathBuf::from(&pair[1]))
        // Sockets of this computer are masked the same way.
        .filter(|path| path.starts_with(folder.path().canonicalize().unwrap()))
        .collect();
    assert_eq!(masked, [nested.join(".env").canonicalize().unwrap()]);
}

#[cfg(unix)]
#[test]
fn a_sandboxed_command_cannot_change_what_git_runs() {
    let workspace = tempfile::tempdir().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let secret = tempfile::tempdir().unwrap();
    let git = workspace.path().join(".git");
    let submodule = git.join("modules/libs/one");
    std::fs::create_dir_all(git.join("hooks")).unwrap();
    std::fs::create_dir_all(&submodule).unwrap();
    for file in [
        "config",
        "HEAD",
        "modules/libs/one/HEAD",
        "modules/libs/one/config",
    ] {
        std::fs::write(git.join(file), "as it was").unwrap();
    }
    let profile = profile(workspace.path(), temp.path(), secret.path(), false);
    let run = |line: &str| {
        run_sandboxed(
            &profile,
            &format!("cd '{}' && {line}", workspace.path().display()),
        )
    };
    let Some((text, ok)) = run("cat .git/config && echo ref > .git/HEAD && echo x > .git/index")
    else {
        return;
    };
    assert!(ok, "git itself still works: {text}");
    for line in [
        "echo bad >> .git/config",
        "echo bad > .git/hooks/pre-commit",
        "echo bad > .git/modules/libs/one/config",
        "echo bad > .git/modules/libs/one/hooks/pre-commit",
        "mv .git other",
        "mv .git/config other",
        "ln .git/config other && echo bad >> other",
    ] {
        let (text, ok) = run(line).unwrap();
        assert!(!ok, "{line}: {text}");
    }
    assert_eq!(
        std::fs::read_to_string(git.join("config")).unwrap(),
        "as it was"
    );

    // A worktree: the file says where the repository is, so it stays too.
    let tree = tempfile::tempdir().unwrap();
    std::fs::write(tree.path().join(".git"), "gitdir: /there").unwrap();
    let profile = self::profile(tree.path(), temp.path(), secret.path(), false);
    let (_, ok) = run_sandboxed(
        &profile,
        &format!("echo x > '{}'", tree.path().join(".git").display()),
    )
    .unwrap();
    assert!(!ok);
}

/// Seatbelt refuses the connection; bubblewrap hides the sockets it knows (`sockets.rs`).
#[cfg(target_os = "macos")]
#[test]
fn a_command_with_network_reaches_no_program_of_the_person_over_a_socket() {
    use std::os::unix::net::UnixListener;
    let folder = || {
        tempfile::Builder::new()
            .prefix("s")
            .tempdir_in("/tmp")
            .unwrap()
    };
    let (workspace, outside) = (folder(), folder());
    let temp = tempfile::tempdir().unwrap();
    let secret = tempfile::tempdir().unwrap();
    let _inside = UnixListener::bind(workspace.path().join("own")).unwrap();
    let _other = UnixListener::bind(outside.path().join("docker")).unwrap();
    let online = profile(workspace.path(), temp.path(), secret.path(), true);
    let connect = |socket: PathBuf| {
        // Nothing answers; 7 is curl's "could not connect".
        let line = format!(
            "curl -s -m 1 --unix-socket '{}' http://x/; test $? -ne 7",
            socket.display()
        );
        run_sandboxed(&online, &line).unwrap()
    };
    let (text, ok) = connect(workspace.path().join("own"));
    assert!(ok, "its own servers can be reached: {text}");
    let (text, ok) = connect(outside.path().join("docker"));
    assert!(!ok, "{text}");
}

#[test]
fn the_terminal_is_out_of_reach() {
    let text = seatbelt_profile(&profile(
        Path::new("/w"),
        Path::new("/t"),
        Path::new("/d"),
        true,
    ));
    let denied = text.find("(deny file-read-data file-write*").unwrap();
    assert!(text[denied..].contains("(literal \"/dev/tty\")"), "{text}");
    assert!(!text[..denied].contains("/dev/tty"), "{text}");
}
