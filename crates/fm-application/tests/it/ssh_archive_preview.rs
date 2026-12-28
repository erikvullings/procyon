//! Previews of archives that live on an SSH server: the viewer's comic pages, the grid
//! thumbnail and the archive summary.

use std::fs;
use std::io::Write as _;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_ssh::fixture::{FIXTURE_PASSWORD, FIXTURE_USERNAME, SshFixture};
use fm_transport_dto::{
    ArchiveSummaryRequestDto, ConnectionConfigurationDto, ConnectionKindDto,
    ConnectionSecretInputDto, ConnectionStatusDto, CreateConnectionRequestDto, HostKeyPolicyDto,
    HostKeyProbeDto, ListDirectoryRequest, ReadFileRangeRequestDto, RuntimeKindDto,
    SshAuthenticationMethodDto, SshConnectionConfigurationDto,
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

fn png() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(4, 4)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("encode the page");
    bytes.into_inner()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_comic_on_an_ssh_server_lists_and_reads_its_pages() {
    let root = tempfile::tempdir().expect("temporary root");
    let service = service(&root);
    let fixture = SshFixture::start().await;
    let connection_id = register_and_trust_connection(&service, &fixture).await;

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file("page 1.png", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(&png()).unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    fs::write(fixture.path("Tintin! #1 (50%) [ü].CBZ"), bytes).unwrap();

    let workspace = service.create_workspace(None).await.expect("workspace");
    let home = Location::parse(&format!("sftp://{connection_id}/")).unwrap();
    let files = service
        .list_directory(ListDirectoryRequest {
            workspace_id: workspace.id,
            pane_id: uuid::Uuid::new_v4(),
            request_id: uuid::Uuid::new_v4(),
            location: home.into(),
            continuation_token: None,
            sort: Vec::new(),
            show_hidden: false,
            folders_first: false,
            show_git_status: false,
        })
        .await
        .expect("list the server folder");
    let file: Location = files
        .entries
        .iter()
        .find(|entry| entry.name.ends_with(".CBZ"))
        .expect("the comic")
        .location
        .clone()
        .into();
    let archive = fm_archive::remote_archive_root(&file);
    let listing = service
        .list_directory(ListDirectoryRequest {
            workspace_id: workspace.id,
            pane_id: uuid::Uuid::new_v4(),
            request_id: uuid::Uuid::new_v4(),
            location: archive.into(),
            continuation_token: None,
            sort: Vec::new(),
            show_hidden: false,
            folders_first: false,
            show_git_status: false,
        })
        .await
        .expect("list the archive");
    assert_eq!(listing.entries.len(), 1, "{:?}", listing.entries);

    let page = service
        .read_file_range(ReadFileRangeRequestDto {
            location: listing.entries[0].location.clone(),
            offset: 0,
            length: 1024,
        })
        .await
        .expect("read the page");
    assert_eq!(page.data, png());
    assert_eq!(listing.entries[0].extension.as_deref(), Some("png"));

    let thumbnail = service.thumbnail(&file.uri, "small").await;
    assert!(thumbnail.is_ok(), "{thumbnail:?}");

    let summary = service
        .archive_summary(ArchiveSummaryRequestDto {
            location: file.into(),
        })
        .await
        .expect("summarize the archive");
    assert_eq!((summary.format.as_str(), summary.file_count), ("zip", 1));
}
