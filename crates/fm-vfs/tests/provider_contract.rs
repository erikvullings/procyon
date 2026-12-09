//! Public contract tests for virtual filesystem providers.

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::{EntryMetadata, Location, ProviderId};
use fm_vfs::{
    ChangeTracking, DirectoryPage, EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderChangeStream, ProviderReadStream, ProviderRegistry, ProviderWriteStream, RemoveOptions,
    TransferCapabilities, TransferEndpoint, VfsError, WriteOptions,
};
use tokio_util::sync::CancellationToken;

struct StubProvider {
    id: ProviderId,
    schemes: &'static [&'static str],
    capabilities: ProviderCapabilities,
}

#[async_trait]
impl FileSystemProvider for StubProvider {
    fn id(&self) -> ProviderId {
        self.id.clone()
    }

    fn schemes(&self) -> &'static [&'static str] {
        self.schemes
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        unreachable!("registry tests do not perform I/O")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        unreachable!("registry tests do not perform I/O")
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        unreachable!("registry tests do not perform I/O")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        unreachable!("registry tests do not perform I/O")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        unreachable!("registry tests do not perform I/O")
    }

    async fn open_read(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        unreachable!("registry tests do not perform I/O")
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        unreachable!("registry tests do not perform I/O")
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        unreachable!("registry tests do not perform I/O")
    }
}

#[test]
fn unsupported_capabilities_are_rejected_before_a_caller_starts_io() {
    let capabilities = ProviderCapabilities::LIST | ProviderCapabilities::READ;
    let mut io_started = false;

    let result = capabilities.require(ProviderCapabilities::WRITE);
    if result.is_ok() {
        io_started = true;
    }

    assert!(matches!(
        result,
        Err(VfsError::UnsupportedCapability { capability })
            if capability == ProviderCapabilities::WRITE
    ));
    assert!(!io_started);
}

#[test]
fn registry_resolves_a_location_to_its_provider() {
    let provider = Arc::new(StubProvider {
        id: ProviderId::new("file"),
        schemes: &[],
        capabilities: ProviderCapabilities::LIST,
    });
    let mut registry = ProviderRegistry::new();
    registry.register(provider);

    let resolved = registry
        .resolve(&Location::new(
            ProviderId::new("file"),
            "file:///Users/erik",
        ))
        .expect("registered provider must resolve");

    assert_eq!(resolved.id(), ProviderId::new("file"));
}

#[test]
fn registry_routes_a_new_scheme_without_domain_registration() {
    let provider = Arc::new(StubProvider {
        id: ProviderId::new("future"),
        schemes: &["future-provider"],
        capabilities: ProviderCapabilities::LIST,
    });
    let mut registry = ProviderRegistry::new();
    registry.register(provider);

    let location = registry
        .parse("future-provider://opaque/path")
        .expect("registered future scheme");
    assert_eq!(location.provider_id, ProviderId::new("future"));
    assert_eq!(
        location.join("child").expect("generic path join"),
        Location::new(
            ProviderId::new("future"),
            "future-provider://opaque/path/child"
        )
    );
}

#[test]
fn registry_returns_a_typed_error_for_an_unknown_provider() {
    let registry = ProviderRegistry::new();

    let error = match registry.resolve(&Location::new(
        ProviderId::new("archive"),
        "archive:///example.zip!/",
    )) {
        Ok(_) => panic!("unknown provider must fail"),
        Err(error) => error,
    };

    assert!(matches!(
        &error,
        VfsError::UnknownProvider { provider_id } if provider_id == &ProviderId::new("archive")
    ));
    assert_eq!(error.code(), "unknownProvider");
}

#[test]
fn every_vfs_error_has_a_stable_machine_readable_code() {
    let errors = [
        VfsError::NotFound {
            location: "file:///missing".to_owned(),
        },
        VfsError::PermissionDenied {
            location: "file:///private".to_owned(),
        },
        VfsError::AlreadyExists {
            location: "file:///existing".to_owned(),
        },
        VfsError::NotADirectory {
            location: "file:///file.txt".to_owned(),
        },
        VfsError::IsADirectory {
            location: "file:///folder".to_owned(),
        },
        VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WATCH,
        },
        VfsError::Cancelled,
        VfsError::Io {
            message: "device unavailable".to_owned(),
        },
        VfsError::InvalidLocation {
            location: "not a URI".to_owned(),
        },
    ];

    assert_eq!(
        errors.map(|error| error.code()),
        [
            "notFound",
            "permissionDenied",
            "alreadyExists",
            "notADirectory",
            "isADirectory",
            "unsupportedCapability",
            "cancelled",
            "io",
            "invalidLocation",
        ]
    );
}

#[test]
fn a_provider_without_the_watch_capability_reports_unsupported_change_tracking_by_default() {
    let provider = StubProvider {
        id: ProviderId::new("search"),
        schemes: &[],
        capabilities: ProviderCapabilities::LIST,
    };

    assert_eq!(provider.change_tracking(), ChangeTracking::Unsupported);
}

#[test]
fn a_provider_advertising_the_watch_capability_reports_native_watch_change_tracking_by_default() {
    let provider = StubProvider {
        id: ProviderId::new("local"),
        schemes: &[],
        capabilities: ProviderCapabilities::LIST | ProviderCapabilities::WATCH,
    };

    assert_eq!(provider.change_tracking(), ChangeTracking::NativeWatch);
}

#[test]
fn transfer_capabilities_default_to_the_provider_id_as_endpoint_and_its_static_bits() {
    let provider = StubProvider {
        id: ProviderId::new("local"),
        schemes: &[],
        capabilities: ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::MOVE
            | ProviderCapabilities::SERVER_SIDE_COPY
            | ProviderCapabilities::RANDOM_ACCESS,
    };

    let transfer = provider
        .transfer_capabilities(&Location::new(ProviderId::new("local"), "file:///tmp"))
        .expect("the default derivation must not fail");

    assert_eq!(transfer.endpoint, TransferEndpoint::new("local"));
    assert!(transfer.server_side_copy);
    assert!(transfer.server_side_move);
    assert!(transfer.random_read);
    // Nothing in `ProviderCapabilities` implies these, so the conservative
    // default is "no" until a provider explicitly overrides.
    assert!(!transfer.random_write);
    assert!(!transfer.resumable_upload);
    assert!(!transfer.resumable_download);
}

#[test]
fn transfer_capabilities_without_the_matching_bits_advertise_nothing() {
    let provider = StubProvider {
        id: ProviderId::new("search"),
        schemes: &[],
        capabilities: ProviderCapabilities::LIST | ProviderCapabilities::READ,
    };

    let transfer = provider
        .transfer_capabilities(&Location::new(ProviderId::new("search"), "search:///q"))
        .expect("the default derivation must not fail");

    assert!(!transfer.server_side_copy);
    assert!(!transfer.server_side_move);
    assert!(!transfer.random_read);
}

#[test]
fn transfer_endpoints_distinguish_two_connections_of_the_same_provider() {
    let first = TransferCapabilities::from_provider_capabilities(
        TransferEndpoint::new("sftp:connection-a"),
        ProviderCapabilities::READ | ProviderCapabilities::WRITE,
    );
    let second = TransferCapabilities::from_provider_capabilities(
        TransferEndpoint::new("sftp:connection-b"),
        ProviderCapabilities::READ | ProviderCapabilities::WRITE,
    );
    let same_as_first = TransferCapabilities::from_provider_capabilities(
        TransferEndpoint::new("sftp:connection-a"),
        ProviderCapabilities::READ | ProviderCapabilities::WRITE,
    );

    assert!(!first.shares_endpoint_with(&second));
    assert!(first.shares_endpoint_with(&same_as_first));
}

#[test]
fn capabilities_match_the_exact_specification_bits() {
    let capabilities = [
        ProviderCapabilities::LIST,
        ProviderCapabilities::READ,
        ProviderCapabilities::WRITE,
        ProviderCapabilities::CREATE_DIRECTORY,
        ProviderCapabilities::RENAME,
        ProviderCapabilities::MOVE,
        ProviderCapabilities::SERVER_SIDE_COPY,
        ProviderCapabilities::DELETE,
        ProviderCapabilities::TRASH,
        ProviderCapabilities::WATCH,
        ProviderCapabilities::RANDOM_ACCESS,
        ProviderCapabilities::SET_TIMESTAMPS,
        ProviderCapabilities::SET_PERMISSIONS,
        ProviderCapabilities::CHECKSUM,
        ProviderCapabilities::CREATE_SYMLINK,
        ProviderCapabilities::CREATE_JUNCTION,
    ];

    for (index, capability) in capabilities.into_iter().enumerate() {
        assert_eq!(capability.bits(), 1 << index);
    }
}

/// A provider whose `open_write` is real (records the size-oblivious calls
/// it received) but that never overrides `open_write_sized` - proving the
/// default forwards to `open_write` and ignores the size hint, so every
/// pre-existing provider keeps compiling and behaving unchanged (task 0110).
struct SizeObliviousProvider {
    open_write_calls: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl FileSystemProvider for SizeObliviousProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("size-oblivious-test-double")
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::WRITE
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        unreachable!("this test never lists")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        unreachable!("this test never reads metadata")
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        unreachable!("this test never creates a directory")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        unreachable!("this test never renames")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        unreachable!("this test never removes")
    }

    async fn open_read(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        unreachable!("this test never reads")
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        self.open_write_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Box::pin(tokio::io::sink()))
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        unreachable!("this test never watches")
    }
}

#[tokio::test]
async fn open_write_sized_defaults_to_open_write_and_ignores_the_size_hint() {
    use tokio::io::AsyncWriteExt;

    let provider = SizeObliviousProvider {
        open_write_calls: std::sync::atomic::AtomicUsize::new(0),
    };
    let destination = Location::new(ProviderId::new("size-oblivious-test-double"), "x:///f");

    let mut writer = provider
        .open_write_sized(
            &destination,
            WriteOptions::default(),
            64 * 1024 * 1024 * 1024,
            CancellationToken::new(),
        )
        .await
        .expect("the default open_write_sized must delegate to open_write");
    writer.shutdown().await.expect("shutdown must succeed");

    assert_eq!(
        provider
            .open_write_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "open_write_sized must forward to open_write by default"
    );
}

#[test]
fn a_provider_without_native_preview_reports_the_capability_unsupported() {
    let provider = StubProvider {
        id: ProviderId::new("file"),
        schemes: &[],
        capabilities: ProviderCapabilities::LIST,
    };
    assert!(
        !provider
            .capabilities()
            .contains(ProviderCapabilities::NATIVE_PREVIEW)
    );
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: Location::new(ProviderId::new("file"), "file:///photo.jpg"),
    };
    let result = futures::executor::block_on(provider.read_preview(
        &entry,
        fm_vfs::PreviewRequest::new(1024),
        CancellationToken::new(),
    ));
    assert!(matches!(
        result,
        Err(VfsError::UnsupportedCapability { capability })
            if capability == ProviderCapabilities::NATIVE_PREVIEW
    ));
}

#[test]
fn preview_requests_clamp_the_edge_and_carry_a_byte_bound() {
    let request = fm_vfs::PreviewRequest::new(u32::MAX);
    assert_eq!(request.max_edge, fm_vfs::MAX_PREVIEW_EDGE);
    assert_eq!(request.max_bytes, fm_vfs::DEFAULT_PREVIEW_MAX_BYTES);
    assert_eq!(fm_vfs::PreviewRequest::new(0).max_edge, 1);
    assert_eq!(request.with_max_bytes(10).max_bytes, 10);
}

#[tokio::test]
async fn a_provider_without_native_revisions_reports_none_by_default() {
    let provider = StubProvider {
        id: ProviderId::new("local"),
        schemes: &[],
        capabilities: ProviderCapabilities::LIST,
    };
    let location = Location::parse("local:///x").expect("location");

    let revisions = provider
        .list_revisions(&location, tokio_util::sync::CancellationToken::new())
        .await
        .expect("default is not an error");

    assert!(revisions.is_none());
}
