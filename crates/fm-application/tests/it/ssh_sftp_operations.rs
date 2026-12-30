//! End-to-end coverage that `local -> SFTP`, `SFTP -> local` and
//! `SFTP -> SFTP` (same connection) copies genuinely flow through the real
//! shared operation engine (task 0104 acceptance criteria), not just through
//! the provider in isolation (see `fm-vfs-sftp`'s own `tests/provider.rs`
//! for that), plus the host-key probe/accept facade methods
//! (`FileManagerService::probe_ssh_host_key`/`accept_ssh_host_key`, spec
//! §6.4) against the same real in-process fixture used by `fm-ssh`'s own
//! tests.

use std::fs;
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_ssh::fixture::{FIXTURE_ONE_TIME_CODE, FIXTURE_PASSWORD, FIXTURE_USERNAME, SshFixture};
use fm_transport_dto::{
    ConnectionConfigurationDto, ConnectionKindDto, ConnectionSecretInputDto, ConnectionStatusDto,
    CreateConnectionRequestDto, HostKeyPolicyDto, HostKeyProbeDto, OperationConflictPolicyDto,
    OperationKindDto, OperationStateDto, RuntimeKindDto, SshAuthenticationMethodDto,
    SshConnectionConfigurationDto, StartOperationRequestDto,
};

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

/// Registers a connection profile pointed at `fixture`, then goes through
/// the full host-key confirmation flow (probe -> accept) exactly as a real
/// client would after seeing [`fm_application::ApplicationError::HostKeyUnverified`]
/// from a first `connect` attempt, and finally confirms `connect` now
/// succeeds. Returns the connection id.
async fn register_and_trust_connection(
    service: &FileManagerService,
    fixture: &SshFixture,
) -> uuid::Uuid {
    register_and_trust_connection_at(service, fixture, fixture.addr).await
}

/// [`register_and_trust_connection`], reaching the fixture at `address` (a proxy in front of it).
async fn register_and_trust_connection_at(
    service: &FileManagerService,
    fixture: &SshFixture,
    address: std::net::SocketAddr,
) -> uuid::Uuid {
    register_connection(service, fixture, address, false).await
}

/// Registers and trusts the connection, with "allow server-side commands" as given.
async fn register_connection(
    service: &FileManagerService,
    fixture: &SshFixture,
    address: std::net::SocketAddr,
    allow_server_commands: bool,
) -> uuid::Uuid {
    let created = service
        .create_connection(CreateConnectionRequestDto {
            name: "Fixture Server".to_owned(),
            kind: ConnectionKindDto::Ssh,
            configuration: ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
                host: address.ip().to_string(),
                port: address.port(),
                username: FIXTURE_USERNAME.to_owned(),
                start_path: Some(format!("/home/{FIXTURE_USERNAME}")),
                authentication: SshAuthenticationMethodDto::Password,
                host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
                keepalive_seconds: None,
                jump: None,
                certificate_file: None,
                allow_server_commands,
            }),
            secret: Some(ConnectionSecretInputDto::Password {
                password: FIXTURE_PASSWORD.to_owned(),
            }),
        })
        .await
        .expect("create_connection must succeed");

    // A connect attempt before the host key is trusted reports the distinct
    // `HostKeyUnverified` status (never `Connected`, and never a generic
    // `Failed` indistinguishable from a wrong password or network outage) -
    // `ConnectionService::connect` never raises this as an `Err`, it always
    // reports it as a tracked status, matching `test_reports_status_...` and
    // every other `connect`/`test` outcome in `fm-connections`' own tests.
    let attempted = service
        .connect_connection(created.id)
        .await
        .expect("connect must not itself error, only report a distinct status");
    assert_eq!(attempted.status, ConnectionStatusDto::HostKeyUnverified);
    let fingerprint = fixture.host_key_fingerprint.clone();

    // Probing reports the same pending fingerprint.
    let probe = service
        .probe_ssh_host_key(created.id)
        .await
        .expect("probe must succeed");
    assert_eq!(
        probe,
        HostKeyProbeDto::Unverified {
            fingerprint: fixture.host_key_fingerprint.clone(),
            hop: None,
        }
    );

    service
        .accept_ssh_host_key(created.id, fingerprint)
        .await
        .expect("accept must succeed");

    // A subsequent probe now reports it as trusted.
    let probe = service
        .probe_ssh_host_key(created.id)
        .await
        .expect("probe must succeed");
    assert_eq!(
        probe,
        HostKeyProbeDto::Trusted {
            fingerprint: fixture.host_key_fingerprint.clone(),
            hop: None,
        }
    );

    let connected = service
        .connect_connection(created.id)
        .await
        .expect("connect must succeed once the host key is trusted");
    assert_eq!(connected.status, ConnectionStatusDto::Connected);

    created.id
}

/// Builds an `sftp://` location from a root-relative Unix-style path (empty
/// for the fixture root itself). The fixture's wire protocol is always
/// Unix-style, independent of the host OS - see `fm_ssh::fixture`'s module
/// doc for why this must not be a native OS path (as `fixture.path()`
/// returns).
fn sftp_location(connection_id: uuid::Uuid, remote_path: &str) -> Location {
    Location::parse(&format!("sftp://{connection_id}/{remote_path}"))
        .expect("sftp location must parse")
}

async fn run_copy(
    service: &FileManagerService,
    source: Location,
    destination_directory: Location,
) -> fm_transport_dto::OperationDto {
    run_transfer(
        service,
        OperationKindDto::Copy,
        source,
        destination_directory,
    )
    .await
}

async fn run_transfer(
    service: &FileManagerService,
    operation_type: OperationKindDto,
    source: Location,
    destination_directory: Location,
) -> fm_transport_dto::OperationDto {
    run_transfer_keeping(service, operation_type, source, destination_directory, None).await
}

async fn run_transfer_keeping(
    service: &FileManagerService,
    operation_type: OperationKindDto,
    source: Location,
    destination_directory: Location,
    keep_modified_times: Option<bool>,
) -> fm_transport_dto::OperationDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type,
                sources: vec![source.into()],
                destination: Some(destination_directory.into()),
                destinations: vec![],
                conflict_policy: OperationConflictPolicyDto::Ask,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: None,
                create_intermediate_directories: false,
                initial_content: None,
                source_url: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                photo_culling: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                image_transform: None,
                pdf_edit: None,
                audio_tag_edit: None,
                comic_compression: None,
                git_commit: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times,
                allow_partial: false,
            },
            None,
        )
        .expect("operation must be accepted");
    for _ in 0..30_000 {
        let current = service
            .get_operation(operation.id.into())
            .expect("operation must be queryable");
        if matches!(
            current.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
                | OperationStateDto::WaitingForConflictResolution
        ) {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("operation did not finish")
}

#[tokio::test]
async fn local_to_sftp_copy_streams_through_the_real_operation_engine() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;

    let local_source = root.path().join("report.txt");
    fs::write(&local_source, b"quarterly figures").unwrap();

    let operation = run_copy(
        &service,
        Location::from_native_path(&local_source).unwrap(),
        sftp_location(connection_id, ""),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    assert_eq!(
        fs::read(fixture.path("report.txt")).unwrap(),
        b"quarterly figures"
    );
    // Confirms "no temporary local files": the only place bytes ever landed
    // is the fixture's own remote root - there is no leftover `.fm-copy-*`
    // artifact anywhere, remote or local.
    let leftover_temp_files = fs::read_dir(fixture.root.path())
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().starts_with(".fm-copy-"));
    assert!(!leftover_temp_files);
}

#[tokio::test]
async fn local_to_sftp_move_copies_then_deletes_the_source() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;

    let local_source = root.path().join("move-me.txt");
    fs::write(&local_source, b"move across providers").unwrap();

    let operation = run_transfer(
        &service,
        OperationKindDto::Move,
        Location::from_native_path(&local_source).unwrap(),
        sftp_location(connection_id, ""),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    assert!(!local_source.exists());
    assert_eq!(
        fs::read(fixture.path("move-me.txt")).unwrap(),
        b"move across providers"
    );
}

#[tokio::test]
async fn sftp_rename_runs_through_the_real_operation_engine() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    fs::write(fixture.path("old-name.txt"), b"rename through operation").unwrap();

    let operation = run_transfer(
        &service,
        OperationKindDto::Rename,
        sftp_location(connection_id, "old-name.txt"),
        sftp_location(connection_id, "new-name.txt"),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    assert!(!fixture.path("old-name.txt").exists());
    assert_eq!(
        fs::read(fixture.path("new-name.txt")).unwrap(),
        b"rename through operation"
    );
}

#[tokio::test]
async fn sftp_to_local_copy_streams_through_the_real_operation_engine() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    fs::write(fixture.path("remote.txt"), b"downloaded via sftp").unwrap();

    let local_destination = root.path().join("downloads");
    fs::create_dir(&local_destination).unwrap();

    let operation = run_copy(
        &service,
        sftp_location(connection_id, "remote.txt"),
        Location::from_native_path(&local_destination).unwrap(),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    assert_eq!(
        fs::read(local_destination.join("remote.txt")).unwrap(),
        b"downloaded via sftp"
    );
}

#[tokio::test]
async fn same_connection_sftp_to_sftp_copy_streams_through_the_real_operation_engine() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    fs::write(fixture.path("source.txt"), b"same-connection transfer").unwrap();
    fs::create_dir(fixture.path("nested")).unwrap();

    let operation = run_copy(
        &service,
        sftp_location(connection_id, "source.txt"),
        sftp_location(connection_id, "nested"),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    assert_eq!(
        fs::read(fixture.path("nested/source.txt")).unwrap(),
        b"same-connection transfer"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_copy_within_the_server_runs_cp_there_when_the_connection_allows_commands() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    fixture.run_commands();
    fixture.withhold_copy_data();
    let connection_id = register_connection(&service, &fixture, fixture.addr, true).await;
    fs::write(fixture.path("source.txt"), b"copied by the server").unwrap();
    fs::create_dir(fixture.path("nested")).unwrap();

    let operation = run_copy(
        &service,
        sftp_location(connection_id, "source.txt"),
        sftp_location(connection_id, "nested"),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    assert_eq!(
        fs::read(fixture.path("nested/source.txt")).unwrap(),
        b"copied by the server"
    );
    let command = fixture
        .last_exec_command
        .lock()
        .unwrap()
        .clone()
        .expect("a command ran on the server");
    let command = String::from_utf8(command).unwrap();
    assert!(command.starts_with("cp "), "unexpected command: {command}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_copy_within_the_server_streams_when_the_server_has_no_cp() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    fixture.run_commands();
    fixture.lack_command("cp");
    fixture.withhold_copy_data();
    let connection_id = register_connection(&service, &fixture, fixture.addr, true).await;
    fs::write(fixture.path("source.txt"), b"streamed instead").unwrap();
    fs::create_dir(fixture.path("nested")).unwrap();

    let operation = run_copy(
        &service,
        sftp_location(connection_id, "source.txt"),
        sftp_location(connection_id, "nested"),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    assert_eq!(
        fs::read(fixture.path("nested/source.txt")).unwrap(),
        b"streamed instead"
    );
}

/// Creates a keyboard-interactive connection (nothing stored) and trusts the fixture's host key.
async fn register_keyboard_interactive(
    service: &FileManagerService,
    fixture: &SshFixture,
) -> uuid::Uuid {
    let created = service
        .create_connection(CreateConnectionRequestDto {
            name: "Two factor".to_owned(),
            kind: ConnectionKindDto::Ssh,
            configuration: ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
                host: fixture.addr.ip().to_string(),
                port: fixture.addr.port(),
                username: FIXTURE_USERNAME.to_owned(),
                start_path: None,
                authentication: SshAuthenticationMethodDto::KeyboardInteractive,
                host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
                keepalive_seconds: None,
                jump: None,
                certificate_file: None,
                allow_server_commands: false,
            }),
            secret: None,
        })
        .await
        .expect("create_connection must succeed");
    let first = service
        .connect_connection(created.id)
        .await
        .expect("connect reports a status");
    assert_eq!(first.status, ConnectionStatusDto::HostKeyUnverified);
    service
        .accept_ssh_host_key(created.id, fixture.host_key_fingerprint.clone())
        .await
        .expect("accept");
    created.id
}

/// The questions of each round an [`answer_prompts`] task has seen.
type SeenRounds = std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>;

/// Answers every round of SSH login questions through `answer`, until the task is aborted.
fn answer_prompts(
    service: &std::sync::Arc<FileManagerService>,
    answer: impl Fn(&[fm_events::SshAuthPromptItem]) -> Option<Vec<String>> + Send + 'static,
) -> (tokio::task::JoinHandle<()>, SeenRounds) {
    let mut subscription = service
        .event_bus()
        .subscribe_all_workspaces(fm_events::SessionId::new("answerer"), None);
    let service = service.clone();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_by_task = seen.clone();
    let task = tokio::spawn(async move {
        while let Ok(event) = subscription.recv().await {
            if let fm_events::SubscriptionEvent::Event(envelope) = event
                && let fm_events::BackendEventPayload::SshAuthPrompt {
                    prompt_id, prompts, ..
                } = envelope.payload
            {
                seen_by_task
                    .lock()
                    .expect("the recorder is not poisoned")
                    .push(prompts.iter().map(|prompt| prompt.text.clone()).collect());
                service
                    .answer_ssh_prompt(prompt_id, answer(&prompts))
                    .expect("the round is waiting");
            }
        }
    });
    (task, seen)
}

#[tokio::test]
async fn a_keyboard_interactive_login_asks_each_round_and_connects() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = std::sync::Arc::new(service(&root));
    let fixture = SshFixture::start().await;
    let id = register_keyboard_interactive(&service, &fixture).await;
    let (answering, seen) = answer_prompts(&service, |prompts| {
        Some(
            prompts
                .iter()
                .map(|prompt| {
                    if prompt.echo {
                        FIXTURE_ONE_TIME_CODE.to_owned()
                    } else {
                        FIXTURE_PASSWORD.to_owned()
                    }
                })
                .collect(),
        )
    });

    let connected = service.connect_connection(id).await.expect("connect");
    answering.abort();

    assert_eq!(connected.status, ConnectionStatusDto::Connected);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            vec!["Password: ".to_owned()],
            vec!["Verification code: ".to_owned()]
        ]
    );
}

#[tokio::test]
async fn cancelling_a_keyboard_interactive_prompt_fails_the_login() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = std::sync::Arc::new(service(&root));
    let fixture = SshFixture::start().await;
    let id = register_keyboard_interactive(&service, &fixture).await;
    let (answering, _) = answer_prompts(&service, |_| None);

    let attempt = service
        .connect_connection(id)
        .await
        .expect("connect reports a status");
    answering.abort();

    assert_ne!(attempt.status, ConnectionStatusDto::Connected);
}

#[tokio::test]
async fn same_connection_sftp_move_uses_the_shared_operation_engine_and_the_server_native_rename() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    fs::write(fixture.path("move-me.txt"), b"moved, not copied").unwrap();
    fs::create_dir(fixture.path("elsewhere")).unwrap();

    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Move,
                sources: vec![sftp_location(connection_id, "move-me.txt").into()],
                destination: Some(sftp_location(connection_id, "elsewhere").into()),
                destinations: vec![],
                conflict_policy: OperationConflictPolicyDto::Ask,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: None,
                create_intermediate_directories: false,
                initial_content: None,
                source_url: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                photo_culling: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                image_transform: None,
                pdf_edit: None,
                audio_tag_edit: None,
                comic_compression: None,
                git_commit: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                allow_partial: false,
            },
            None,
        )
        .expect("operation must be accepted");
    let mut final_state = None;
    for _ in 0..30_000 {
        let current = service.get_operation(operation.id.into()).unwrap();
        if matches!(
            current.state,
            OperationStateDto::Completed | OperationStateDto::Failed
        ) {
            final_state = Some(current.state);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    assert_eq!(final_state, Some(OperationStateDto::Completed));
    assert!(!fixture.path("move-me.txt").exists());
    assert_eq!(
        fs::read(fixture.path("elsewhere/move-me.txt")).unwrap(),
        b"moved, not copied"
    );
}

#[tokio::test]
async fn cancelling_a_local_to_sftp_copy_mid_transfer_leaves_no_partial_file_anywhere() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;

    // A large sparse source file streams slowly enough over the (real,
    // loopback) SFTP wire protocol to reliably observe the operation in
    // `Running` state before it finishes, mirroring
    // `copy_file_operation.rs`'s `cancellation_removes_the_private_partial_destination`.
    let source_path = root.path().join("large-sparse.bin");
    fs::File::create(&source_path)
        .unwrap()
        .set_len(64 * 1024 * 1024)
        .unwrap();

    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Copy,
                sources: vec![Location::from_native_path(&source_path).unwrap().into()],
                destination: Some(sftp_location(connection_id, "").into()),
                destinations: vec![],
                conflict_policy: OperationConflictPolicyDto::Ask,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: None,
                create_intermediate_directories: false,
                initial_content: None,
                source_url: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                photo_culling: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                image_transform: None,
                pdf_edit: None,
                audio_tag_edit: None,
                comic_compression: None,
                git_commit: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                allow_partial: false,
            },
            None,
        )
        .expect("operation must be accepted");

    let mut cancellation_requested = false;
    for _ in 0..1_000 {
        if service.get_operation(operation.id.into()).unwrap().state == OperationStateDto::Running {
            service.cancel_operation(operation.id.into()).unwrap();
            cancellation_requested = true;
            break;
        }
        // A yield-only loop can exhaust all iterations before the scheduler
        // starts this job on a loaded CI runner.
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        cancellation_requested,
        "operation did not start in time to exercise mid-transfer cancellation"
    );
    for _ in 0..3_000 {
        let state = service.get_operation(operation.id.into()).unwrap().state;
        if state == OperationStateDto::Cancelled {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    assert_eq!(
        service.get_operation(operation.id.into()).unwrap().state,
        OperationStateDto::Cancelled
    );
    // No final destination file was ever published...
    assert!(!fixture.path("large-sparse.bin").exists());
    // ...and no `.fm-copy-*` remote temporary file was left behind either -
    // the operation engine's `cleanup_partial` calls
    // `SftpFileSystemProvider::discard_copy` on cancellation, exactly like
    // every other provider.
    let remaining: Vec<_> = fs::read_dir(fixture.root.path())
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(
        remaining.is_empty(),
        "expected an empty remote root after cleanup, found {remaining:?}"
    );
}

#[tokio::test]
async fn accept_ssh_host_key_rejects_a_stale_fingerprint_that_no_longer_matches() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;

    let created = service
        .create_connection(CreateConnectionRequestDto {
            name: "Fixture Server".to_owned(),
            kind: ConnectionKindDto::Ssh,
            configuration: ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
                host: fixture.addr.ip().to_string(),
                port: fixture.addr.port(),
                username: FIXTURE_USERNAME.to_owned(),
                start_path: Some(format!("/home/{FIXTURE_USERNAME}")),
                authentication: SshAuthenticationMethodDto::Password,
                host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
                keepalive_seconds: None,
                jump: None,
                certificate_file: None,
                allow_server_commands: false,
            }),
            secret: Some(ConnectionSecretInputDto::Password {
                password: FIXTURE_PASSWORD.to_owned(),
            }),
        })
        .await
        .expect("create_connection must succeed");

    let error = service
        .accept_ssh_host_key(created.id, "SHA256:not-the-real-fingerprint".to_owned())
        .await
        .expect_err("accepting a fingerprint that does not match must fail");
    assert!(matches!(
        error,
        fm_application::ApplicationError::InvalidRequest(_)
            | fm_application::ApplicationError::Rejected(_)
    ));
}

/// A `PrivateKeyPath` secret is read fresh from disk at dial time (matching
/// `ssh`'s own `IdentityFile` handling) rather than stored at rest - this
/// connects using only a path to the fixture's authorized key file, never
/// the key's own bytes.
#[tokio::test]
async fn private_key_path_authentication_reads_the_key_file_and_connects() {
    let root = tempfile::tempdir().expect("temp workspace root");
    let service = service(&root);
    let fixture = SshFixture::start().await;

    let key_dir = tempfile::tempdir().expect("temp dir for the key file");
    let key_path = key_dir.path().join("id_test");
    let key_text = fixture
        .authorized_client_key
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .expect("serializing the fixture key must succeed");
    fs::write(&key_path, key_text.as_bytes()).expect("writing the key file must succeed");

    let created = service
        .create_connection(CreateConnectionRequestDto {
            name: "Fixture Server (key path)".to_owned(),
            kind: ConnectionKindDto::Ssh,
            configuration: ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
                host: fixture.addr.ip().to_string(),
                port: fixture.addr.port(),
                username: FIXTURE_USERNAME.to_owned(),
                start_path: Some(format!("/home/{FIXTURE_USERNAME}")),
                authentication: SshAuthenticationMethodDto::PrivateKey,
                host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
                keepalive_seconds: None,
                jump: None,
                certificate_file: None,
                allow_server_commands: false,
            }),
            secret: Some(ConnectionSecretInputDto::PrivateKeyPath {
                path: key_path.to_string_lossy().into_owned(),
                passphrase: None,
            }),
        })
        .await
        .expect("create_connection must succeed");

    let attempted = service
        .connect_connection(created.id)
        .await
        .expect("connect must not itself error, only report a distinct status");
    assert_eq!(attempted.status, ConnectionStatusDto::HostKeyUnverified);

    service
        .accept_ssh_host_key(created.id, fixture.host_key_fingerprint.clone())
        .await
        .expect("accept must succeed");

    let connected = service
        .connect_connection(created.id)
        .await
        .expect("connect must succeed once the host key is trusted");
    assert_eq!(connected.status, ConnectionStatusDto::Connected);
}

/// A `PrivateKeyPath` pointing at a file that does not exist must not
/// silently report a bare `Failed` - the specific reason (spec-required
/// `lastError` visibility, this task's own follow-up work) must mention the
/// path so a user can actually act on it.
#[tokio::test]
async fn private_key_path_authentication_reports_the_missing_file_in_last_error() {
    let root = tempfile::tempdir().expect("temp workspace root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let key_dir = tempfile::tempdir().expect("temp dir for the (absent) key file");
    let missing_path = key_dir.path().join("does-not-exist");

    let created = service
        .create_connection(CreateConnectionRequestDto {
            name: "Fixture Server (missing key path)".to_owned(),
            kind: ConnectionKindDto::Ssh,
            configuration: ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
                host: fixture.addr.ip().to_string(),
                port: fixture.addr.port(),
                username: FIXTURE_USERNAME.to_owned(),
                start_path: Some(format!("/home/{FIXTURE_USERNAME}")),
                authentication: SshAuthenticationMethodDto::PrivateKey,
                host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
                keepalive_seconds: None,
                jump: None,
                certificate_file: None,
                allow_server_commands: false,
            }),
            secret: Some(ConnectionSecretInputDto::PrivateKeyPath {
                path: missing_path.to_string_lossy().into_owned(),
                passphrase: None,
            }),
        })
        .await
        .expect("create_connection must succeed");

    let attempted = service
        .test_connection(created.id)
        .await
        .expect("test must not itself error, only report a distinct status");
    assert_eq!(attempted.status, ConnectionStatusDto::Failed);
    let last_error = attempted
        .last_error
        .expect("a failed private-key-path attempt must explain why");
    assert!(
        last_error.contains(&missing_path.to_string_lossy().into_owned()),
        "expected the missing path in the error, got: {last_error}"
    );
}

/// The embedded terminal drawer's SSH extension (task 0105): opening a
/// remote shell on a trusted SSH connection drives a real PTY channel over
/// the same fixture the SFTP tests above use, without a local shell ever
/// being involved.
#[tokio::test]
async fn open_remote_shell_streams_a_real_remote_pty_over_the_pooled_ssh_connection() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;

    let channel = service
        .open_remote_shell(connection_id, None, "xterm-256color", 80, 24)
        .await
        .expect("opening a remote shell on a trusted SSH connection must succeed");
    let mut reader = channel.reader;

    channel
        .writer
        .write(b"ping")
        .await
        .expect("writing to the remote shell must succeed");
    let event = reader
        .next()
        .await
        .expect("an echoed event must arrive before the channel closes");
    assert_eq!(
        event,
        fm_application::RemoteShellEvent::Data(b"ping".to_vec())
    );
}

/// A remote shell channel is not silently opened (or opened locally as a
/// fallback) for a connection that does not exist - mirrors task 0105's
/// "unsupported schemes still fail explicitly" acceptance criterion.
#[tokio::test]
async fn open_remote_shell_reports_not_found_for_an_unknown_connection() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);

    let error = service
        .open_remote_shell(uuid::Uuid::new_v4(), None, "xterm-256color", 80, 24)
        .await
        .expect_err("an unknown connection id must not silently open a channel");

    assert_eq!(error, fm_application::ApplicationError::NotFound);
}

/// Task 0505: a connection that names another saved connection as its jump host reaches its
/// server through that host's `direct-tcpip` channel, and a loop is refused.
#[tokio::test]
async fn a_connection_reaches_its_server_through_a_saved_jump_host() {
    let root = tempfile::tempdir().expect("temp dir");
    let service = service(&root);
    let jump_server = SshFixture::start().await;
    let target_server = SshFixture::start().await;
    let jump_id = register_and_trust_connection(&service, &jump_server).await;

    let create = |server: &SshFixture, jump: Option<String>| CreateConnectionRequestDto {
        name: "Behind the jump host".to_owned(),
        kind: ConnectionKindDto::Ssh,
        configuration: ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
            host: server.addr.ip().to_string(),
            port: server.addr.port(),
            username: FIXTURE_USERNAME.to_owned(),
            start_path: None,
            authentication: SshAuthenticationMethodDto::Password,
            host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
            keepalive_seconds: None,
            jump,
            certificate_file: None,
            allow_server_commands: false,
        }),
        secret: Some(ConnectionSecretInputDto::Password {
            password: FIXTURE_PASSWORD.to_owned(),
        }),
    };
    let target = service
        .create_connection(create(&target_server, Some(jump_id.to_string())))
        .await
        .expect("create the target");
    service
        .accept_ssh_host_key(target.id, target_server.host_key_fingerprint.clone())
        .await
        .expect("trust the target's host key");
    let connected = service
        .connect_connection(target.id)
        .await
        .expect("connect reports a status");
    assert_eq!(connected.status, ConnectionStatusDto::Connected);
    assert!(
        jump_server
            .forwarded_connections
            .load(std::sync::atomic::Ordering::SeqCst)
            >= 1,
        "the connection went through the jump host"
    );

    // A connection naming itself as its jump host cannot connect.
    let looping = service
        .create_connection(create(&target_server, None))
        .await
        .expect("create");
    service
        .accept_ssh_host_key(looping.id, target_server.host_key_fingerprint.clone())
        .await
        .expect("trust");
    let update = create(&target_server, Some(looping.id.to_string()));
    let updated = service
        .update_connection(
            looping.id,
            fm_transport_dto::UpdateConnectionRequestDto {
                name: "Loop".to_owned(),
                kind: update.kind,
                configuration: update.configuration,
                secret: None,
            },
        )
        .await
        .expect("update");
    let attempt = service
        .connect_connection(updated.id)
        .await
        .expect("connect reports a status");
    assert_ne!(attempt.status, ConnectionStatusDto::Connected);
}

/// Task 0505: probing a connection behind an untrusted jump host names that hop, and accepting
/// trusts the hop's key (not the target's); once the hop is trusted the target's key is next.
#[tokio::test]
async fn probing_a_connection_behind_a_jump_host_names_the_hop_that_needs_confirming() {
    let root = tempfile::tempdir().expect("temp dir");
    let service = service(&root);
    let jump_server = SshFixture::start().await;
    let target_server = SshFixture::start().await;
    let ssh = |server: &SshFixture, name: &str, jump: Option<String>| CreateConnectionRequestDto {
        name: name.to_owned(),
        kind: ConnectionKindDto::Ssh,
        configuration: ConnectionConfigurationDto::Ssh(SshConnectionConfigurationDto {
            host: server.addr.ip().to_string(),
            port: server.addr.port(),
            username: FIXTURE_USERNAME.to_owned(),
            start_path: None,
            authentication: SshAuthenticationMethodDto::Password,
            host_key_policy: HostKeyPolicyDto::PromptOnFirstUse,
            keepalive_seconds: None,
            jump,
            certificate_file: None,
            allow_server_commands: false,
        }),
        secret: Some(ConnectionSecretInputDto::Password {
            password: FIXTURE_PASSWORD.to_owned(),
        }),
    };
    let jump = service
        .create_connection(ssh(&jump_server, "Bastion", None))
        .await
        .expect("create the jump host");
    let target = service
        .create_connection(ssh(&target_server, "Inner", Some(jump.id.to_string())))
        .await
        .expect("create the target");

    let probe = service
        .probe_ssh_host_key(target.id)
        .await
        .expect("probe through the chain");
    let HostKeyProbeDto::Unverified { fingerprint, hop } = probe else {
        panic!("the jump host is not trusted yet: {probe:?}");
    };
    assert_eq!(fingerprint, jump_server.host_key_fingerprint);
    let hop = hop.expect("the hop is named");
    assert_eq!((hop.connection_id, hop.name.as_str()), (jump.id, "Bastion"));

    // Accepting through the target trusts the jump host's key.
    service
        .accept_ssh_host_key(target.id, fingerprint)
        .await
        .expect("accept the hop");
    let probe = service
        .probe_ssh_host_key(target.id)
        .await
        .expect("probe again");
    assert_eq!(
        probe,
        HostKeyProbeDto::Unverified {
            fingerprint: target_server.host_key_fingerprint.clone(),
            hop: None,
        }
    );
}

/// Task 0505: importing `~/.ssh/config` creates a connection per alias, wires `ProxyJump`
/// between them, and a second import updates by alias without duplicating or touching the key.
#[tokio::test]
async fn importing_an_ssh_config_creates_then_updates_connections_by_alias() {
    let root = tempfile::tempdir().expect("temp dir");
    let service = service(&root);
    let config = root.path().join("ssh_config");
    fs::write(
        &config,
        "Host bastion\n  HostName bastion.example.org\n  User ops\n  IdentityFile ~/.ssh/bastion\n\n\
         Host inner\n  HostName 10.0.0.5\n  Port 2200\n  User deploy\n  ProxyJump bastion\n\n\
         Host *\n  User fallback\n",
    )
    .expect("write config");

    let preview = service
        .preview_ssh_config_import_from(config.clone())
        .await
        .expect("preview");
    assert!(preview.found);
    let aliases: Vec<_> = preview
        .hosts
        .iter()
        .map(|host| host.alias.as_str())
        .collect();
    assert_eq!(aliases, ["bastion", "inner"]);
    assert_eq!(preview.hosts[1].jump.as_deref(), Some("bastion"));
    assert!(
        preview
            .hosts
            .iter()
            .all(|host| host.existing_connection_id.is_none())
    );

    let result = service
        .import_ssh_config_from(
            config.clone(),
            vec!["bastion".to_owned(), "inner".to_owned(), "gone".to_owned()],
        )
        .await
        .expect("import");
    assert_eq!((result.created, result.updated), (2, 0));
    assert_eq!(result.missing, ["gone"]);

    let connections = service.list_connections().await.expect("list");
    let find = |name: &str| {
        connections
            .iter()
            .find(|connection| connection.name == name)
            .unwrap_or_else(|| panic!("{name} was imported"))
    };
    let (bastion, inner) = (find("bastion"), find("inner"));
    let ConnectionConfigurationDto::Ssh(inner_ssh) = &inner.configuration else {
        panic!("an SSH connection");
    };
    assert_eq!(
        (
            inner_ssh.host.as_str(),
            inner_ssh.port,
            inner_ssh.username.as_str()
        ),
        ("10.0.0.5", 2200, "deploy")
    );
    assert_eq!(
        inner_ssh.jump.as_deref(),
        Some(bastion.id.to_string().as_str())
    );
    let ConnectionConfigurationDto::Ssh(bastion_ssh) = &bastion.configuration else {
        panic!("an SSH connection");
    };
    assert_eq!(
        bastion_ssh.authentication,
        SshAuthenticationMethodDto::PrivateKey
    );
    assert_eq!(bastion_ssh.username, "ops");
    assert!(bastion.has_credential);

    // The server moved: a re-import updates, keeps the key and does not duplicate.
    fs::write(
        &config,
        "Host bastion\n  HostName moved.example.org\n  User ops\n  IdentityFile ~/.ssh/other\n",
    )
    .expect("rewrite config");
    let result = service
        .import_ssh_config_from(config, vec!["bastion".to_owned()])
        .await
        .expect("re-import");
    assert_eq!((result.created, result.updated), (0, 1));
    let connections = service.list_connections().await.expect("list");
    assert_eq!(connections.len(), 2);
    let bastion = connections
        .iter()
        .find(|connection| connection.name == "bastion")
        .expect("still there");
    let ConnectionConfigurationDto::Ssh(ssh) = &bastion.configuration else {
        panic!("an SSH connection");
    };
    assert_eq!(ssh.host, "moved.example.org");
    assert_eq!(ssh.authentication, SshAuthenticationMethodDto::PrivateKey);
    assert!(bastion.has_credential);
}

/// Task 0494: a copy that crosses providers keeps the source's modification time, in both
/// directions, to the second (SFTPv3 resolution).
#[tokio::test]
async fn cross_provider_copies_keep_the_modification_time() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    let then = std::time::UNIX_EPOCH + Duration::from_secs(1_577_934_245); // 2020-01-02 03:04:05 UTC

    let local_source = root.path().join("dated.txt");
    fs::write(&local_source, b"old news").unwrap();
    fs::File::options()
        .write(true)
        .open(&local_source)
        .unwrap()
        .set_modified(then)
        .unwrap();
    let up = run_copy(
        &service,
        Location::from_native_path(&local_source).unwrap(),
        sftp_location(connection_id, ""),
    )
    .await;
    assert_eq!(up.state, OperationStateDto::Completed);
    assert_eq!(
        fs::metadata(fixture.path("dated.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        then,
        "local -> SFTP"
    );

    let download_directory = root.path().join("down");
    fs::create_dir(&download_directory).unwrap();
    let down = run_copy(
        &service,
        sftp_location(connection_id, "dated.txt"),
        Location::from_native_path(&download_directory).unwrap(),
    )
    .await;
    assert_eq!(down.state, OperationStateDto::Completed);
    assert_eq!(
        fs::metadata(download_directory.join("dated.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        then,
        "SFTP -> local"
    );
}

fn set_modified(path: &std::path::Path, time: std::time::SystemTime) {
    let mut options = fs::File::options();
    #[cfg(not(windows))]
    options.read(true);
    // Windows opens a directory only with backup semantics, and sets times only with write access.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0000_0100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    options
        .open(path)
        .expect("opens")
        .set_times(std::fs::FileTimes::new().set_modified(time))
        .expect("sets the time");
}

/// Task 0494: the person can turn it off, and the copy then keeps the time the server assigned.
#[tokio::test]
async fn the_modification_time_is_not_kept_when_the_operation_turns_it_off() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    let then = std::time::UNIX_EPOCH + Duration::from_secs(1_577_934_245);
    let local_source = root.path().join("dated.txt");
    fs::write(&local_source, b"old news").unwrap();
    set_modified(&local_source, then);

    let copied = run_transfer_keeping(
        &service,
        OperationKindDto::Copy,
        Location::from_native_path(&local_source).unwrap(),
        sftp_location(connection_id, ""),
        Some(false),
    )
    .await;
    assert_eq!(copied.state, OperationStateDto::Completed);
    assert_ne!(
        fs::metadata(fixture.path("dated.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        then
    );
}

/// Task 0494: a folder that crossed providers gets its own date after its contents are written.
#[tokio::test]
async fn a_copied_folder_keeps_its_modification_time_across_providers() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    let then = std::time::UNIX_EPOCH + Duration::from_secs(1_577_934_245);
    let folder = root.path().join("album");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("one.txt"), b"1").unwrap();
    fs::write(folder.join("two.txt"), b"2").unwrap();
    set_modified(&folder, then);

    let copied = run_copy(
        &service,
        Location::from_native_path(&folder).unwrap(),
        sftp_location(connection_id, ""),
    )
    .await;
    assert_eq!(copied.state, OperationStateDto::Completed);
    assert_eq!(
        fs::metadata(fixture.path("album"))
            .unwrap()
            .modified()
            .unwrap(),
        then
    );
}

/// Forwards TCP between a client and `target`, delaying every chunk by `one_way` in each
/// direction: a stand-in for `tc netem` that works on every platform. Returns the proxy's address.
async fn delaying_proxy(target: std::net::SocketAddr, one_way: Duration) -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc;
    use tokio::time::Instant;

    async fn forward(
        mut from: tokio::net::tcp::OwnedReadHalf,
        mut to: tokio::net::tcp::OwnedWriteHalf,
        one_way: Duration,
    ) {
        let (queue, mut delayed) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
        let writer = tokio::spawn(async move {
            while let Some((due, bytes)) = delayed.recv().await {
                tokio::time::sleep_until(due).await;
                if to.write_all(&bytes).await.is_err() {
                    break;
                }
            }
            let _ = to.shutdown().await;
        });
        let mut buffer = vec![0_u8; 64 * 1024];
        while let Ok(read) = from.read(&mut buffer).await {
            if read == 0
                || queue
                    .send((Instant::now() + one_way, buffer[..read].to_vec()))
                    .is_err()
            {
                break;
            }
        }
        drop(queue);
        let _ = writer.await;
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("proxy binds");
    let address = listener.local_addr().expect("proxy address");
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let Ok(server) = TcpStream::connect(target).await else {
                continue;
            };
            let (client_read, client_write) = client.into_split();
            let (server_read, server_write) = server.into_split();
            tokio::spawn(forward(client_read, server_write, one_way));
            tokio::spawn(forward(server_read, client_write, one_way));
        }
    });
    address
}

/// Task 0493 benchmark: how fast a streamed copy runs between an SFTP server that is 0, 30 and
/// 100 ms away (round trip, a delaying proxy) and the disk. Run by hand and read the output:
///
/// `cargo nextest run -p fm-application --test it ssh_sftp_operations:: --run-ignored only \
///   --no-capture transfer_speed_over_latency`
///
/// `BENCH_BYTES` sets the size (default 16 MiB). Uploads are left out unless `BENCH_UPLOAD` is
/// set: an upload of about 1 MiB or more does not finish against the fixture (see
/// `an_upload_of_a_mebibyte_in_large_writes_is_acknowledged` in `fm-vfs-sftp`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "benchmark: run by hand"]
async fn transfer_speed_over_latency() {
    let size: usize = std::env::var("BENCH_BYTES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(16 * 1024 * 1024);
    let long_ago = std::time::UNIX_EPOCH + Duration::from_secs(1_577_934_245);
    for round_trip_ms in [0_u64, 30, 100] {
        let root = tempfile::tempdir().expect("temporary root");
        let service = service(&root);
        let fixture = SshFixture::start().await;
        let proxy = if std::env::var_os("BENCH_DIRECT").is_some() {
            fixture.addr
        } else {
            delaying_proxy(fixture.addr, Duration::from_millis(round_trip_ms / 2)).await
        };
        let connection_id = register_and_trust_connection_at(&service, &fixture, proxy).await;
        // A file that was just written is waited for until it stops changing; age it.
        fs::write(fixture.path("big.bin"), vec![0x5A; size]).unwrap();
        set_modified(&fixture.path("big.bin"), long_ago);

        let download_directory = root.path().join("down");
        fs::create_dir(&download_directory).unwrap();
        let started = std::time::Instant::now();
        let down = run_copy(
            &service,
            sftp_location(connection_id, "big.bin"),
            Location::from_native_path(&download_directory).unwrap(),
        )
        .await;
        let download = started.elapsed();
        assert_eq!(down.state, OperationStateDto::Completed);
        let rate = |elapsed: Duration| size as f64 / 1_048_576.0 / elapsed.as_secs_f64();
        let mut line = format!(
            "round trip {round_trip_ms:>3} ms: download {:>6.1} MB/s ({:.2} s)",
            rate(download),
            download.as_secs_f64()
        );
        if std::env::var_os("BENCH_UPLOAD").is_some() {
            let source = root.path().join("up.bin");
            fs::write(&source, vec![0x5A; size]).unwrap();
            set_modified(&source, long_ago);
            let started = std::time::Instant::now();
            let up = run_copy(
                &service,
                Location::from_native_path(&source).unwrap(),
                sftp_location(connection_id, ""),
            )
            .await;
            let upload = started.elapsed();
            assert_eq!(up.state, OperationStateDto::Completed);
            line.push_str(&format!(
                ", upload {:>6.1} MB/s ({:.2} s)",
                rate(upload),
                upload.as_secs_f64()
            ));
        }
        eprintln!("{line}");
    }
}

async fn run_archive(
    service: &FileManagerService,
    operation_type: OperationKindDto,
    sources: Vec<Location>,
    destination: Location,
    options: Option<fm_transport_dto::ArchiveCreateOptionsDto>,
) -> fm_transport_dto::OperationDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type,
                sources: sources.into_iter().map(Into::into).collect(),
                destination: Some(destination.into()),
                destinations: vec![],
                conflict_policy: OperationConflictPolicyDto::Ask,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: options,
                create_intermediate_directories: false,
                initial_content: None,
                source_url: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                photo_culling: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                image_transform: None,
                pdf_edit: None,
                audio_tag_edit: None,
                comic_compression: None,
                git_commit: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                allow_partial: false,
            },
            None,
        )
        .expect("operation must be accepted");
    for _ in 0..30_000 {
        let current = service
            .get_operation(operation.id.into())
            .expect("operation must be queryable");
        if matches!(
            current.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
        ) {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("archive operation did not finish")
}

/// Task 0498: the archive of a local folder is created straight on an SFTP server.
#[tokio::test]
async fn a_local_folder_is_archived_onto_an_sftp_server() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    let folder = root.path().join("project");
    fs::create_dir_all(folder.join("src")).unwrap();
    fs::write(folder.join("src/main.rs"), b"fn main() {}").unwrap();

    let operation = run_archive(
        &service,
        OperationKindDto::CreateArchive,
        vec![Location::from_native_path(&folder).unwrap()],
        sftp_location(connection_id, "project.zip"),
        None,
    )
    .await;

    assert_eq!(
        operation.state,
        OperationStateDto::Completed,
        "{operation:?}"
    );
    let mut archive =
        zip::ZipArchive::new(fs::File::open(fixture.path("project.zip")).unwrap()).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("project/src/main.rs").unwrap(),
        &mut text,
    )
    .unwrap();
    assert_eq!(text, "fn main() {}");
    assert!(folder.exists(), "createArchive keeps the sources");
}

/// Task 0498: a folder on an SFTP server is packed into a local archive, and "move to archive"
/// removes it from the server only once the archive exists.
#[tokio::test]
async fn an_sftp_folder_is_archived_locally_and_moved() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;
    fs::create_dir_all(fixture.path("logs/old")).unwrap();
    fs::write(fixture.path("logs/today.log"), b"fresh").unwrap();
    fs::write(fixture.path("logs/old/last.log"), b"stale").unwrap();
    let archive_path = root.path().join("logs.tar.gz");

    let operation = run_archive(
        &service,
        OperationKindDto::MoveToArchive,
        vec![sftp_location(connection_id, "logs")],
        Location::from_native_path(&archive_path).unwrap(),
        None,
    )
    .await;

    assert_eq!(
        operation.state,
        OperationStateDto::Completed,
        "{operation:?}"
    );
    assert!(
        !fixture.path("logs").exists(),
        "the server copy is moved away"
    );
    let decoder = flate2::read::GzDecoder::new(fs::File::open(&archive_path).unwrap());
    let mut tar = tar::Archive::new(decoder);
    let names: Vec<String> = tar
        .entries()
        .unwrap()
        .map(|entry| {
            entry
                .unwrap()
                .path()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(
        names.iter().any(|name| name.ends_with("logs/old/last.log")),
        "{names:?}"
    );
    assert!(
        names.iter().any(|name| name.ends_with("logs/today.log")),
        "{names:?}"
    );
}
