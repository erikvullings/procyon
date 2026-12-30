use std::sync::{Arc, atomic::AtomicU64};

use async_trait::async_trait;
use fm_domain::{EntryMetadata, EntrySummary, Location, ProviderId};
use tokio_util::sync::CancellationToken;

use crate::{
    AttributeChange, AttributeSnapshot, AttributeSupport, CarryOptions, ChangeBatch,
    ChangeTracking, CopyCommitOptions, DirectoryPage, EntryRef, EntryRevision, FileIdentity,
    ItemDescriptionSupport, ListOptions, MetadataLoss, PhotoFacet, PreviewRequest,
    ProviderCapabilities, ProviderChangeStream, ProviderPreview, ProviderReadStream,
    ProviderWriteStream, RemoveOptions, RemoveReport, TransferCapabilities, TransferEndpoint,
    VfsError, WriteOptions,
};

/// Provider-neutral asynchronous filesystem interface.
///
/// Implementations may represent local files, archives, remote stores or
/// virtual result sets. Callers must check [`Self::capabilities`] before
/// invoking a capability-gated operation.
#[async_trait]
pub trait FileSystemProvider: Send + Sync {
    /// Returns the stable id used by owned [`Location`] values.
    fn id(&self) -> ProviderId;

    /// Declares the URI schemes routed to this provider.
    ///
    /// Providers whose id equals their sole scheme may keep the default.
    fn schemes(&self) -> &'static [&'static str] {
        &[]
    }

    /// Validates an opaque location before any provider operation.
    ///
    /// The default supports providers whose id and URI scheme are identical.
    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        let provider_id = self.id();
        let scheme = location.scheme().map_err(|_| VfsError::InvalidLocation {
            location: location.uri.clone(),
        })?;
        let owned_scheme = if self.schemes().is_empty() {
            scheme == provider_id.as_str()
        } else {
            self.schemes().contains(&scheme)
        };
        if location.provider_id == provider_id && owned_scheme {
            Ok(())
        } else {
            Err(VfsError::InvalidLocation {
                location: location.uri.clone(),
            })
        }
    }

    /// Reports the operations this provider currently supports.
    fn capabilities(&self) -> ProviderCapabilities;

    /// Reports capabilities for a concrete location when a provider contains backends with
    /// different support levels. Providers with uniform behavior inherit the static result.
    fn capabilities_for(&self, _location: &Location) -> Result<ProviderCapabilities, VfsError> {
        Ok(self.capabilities())
    }

    /// Reports the transfer-planning capabilities of a concrete location
    /// (task 0108), including the [`TransferEndpoint`] identifying which
    /// backend it lives on.
    ///
    /// The default derives them from [`Self::capabilities_for`] and uses the
    /// provider id as the endpoint, which is only correct for providers with a
    /// single backend (such as the local filesystem). Any provider that can
    /// address more than one host, connection or volume **must** override this
    /// so two different connections do not compare equal — otherwise the
    /// operation planner would pick a same-backend fast path across
    /// unrelated servers.
    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        Ok(TransferCapabilities::from_provider_capabilities(
            TransferEndpoint::new(self.id().to_string()),
            self.capabilities_for(location)?,
        ))
    }

    /// Reports how this provider's directory contents can be tracked for
    /// external changes (task 0109).
    ///
    /// The default derives a [`ChangeTracking`] from [`Self::capabilities`]:
    /// providers advertising [`ProviderCapabilities::WATCH`] are assumed to
    /// stream real native events through [`Self::watch`], everything else is
    /// [`ChangeTracking::Unsupported`]. Providers whose [`Self::watch`] is
    /// backed by a remote delta/sync-token API, or that only support
    /// conservative polling, must override this.
    fn change_tracking(&self) -> ChangeTracking {
        if self.capabilities().contains(ProviderCapabilities::WATCH) {
            ChangeTracking::NativeWatch
        } else {
            ChangeTracking::Unsupported
        }
    }

    /// Lists one page of a directory.
    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError>;

    /// Lists one page of every file below `location` at any depth, without descending directory
    /// by directory (task 0523). Entries are files only; their locations are the full ones.
    ///
    /// `Ok(None)` means the provider has no flat listing (the default); a search then walks
    /// directory by directory with [`Self::list`]. Object stores, whose keys are already flat,
    /// override it so a recursive search costs one listing rather than one per folder.
    async fn list_flat(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<Option<DirectoryPage>, VfsError> {
        Ok(None)
    }

    /// Asks the provider's own index for the files and folders below `location` whose name may
    /// contain `query` (task 0523), one page at a time. The answer is a superset the caller still
    /// filters by name, because a service search is fuzzy and may also match content.
    ///
    /// `Ok(None)` means the provider has no server-side name search (the default).
    async fn search_names(
        &self,
        _location: &Location,
        _query: &str,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<Option<DirectoryPage>, VfsError> {
        Ok(None)
    }

    /// Asks the provider to find the files below `location` that contain the literal `needle`
    /// (task 0506), for example `grep -rlF` on a server, so the caller reads only those instead
    /// of every file. The answer is a superset the caller still verifies by reading each file.
    ///
    /// `Ok(None)` means the provider cannot (the default).
    async fn search_contents(
        &self,
        _location: &Location,
        _needle: &str,
        _case_sensitive: bool,
        _cancellation: CancellationToken,
    ) -> Result<Option<DirectoryPage>, VfsError> {
        Ok(None)
    }

    /// The total size in bytes of everything below `location`, when the provider can answer
    /// without walking it (task 0506: `du` on a server). `Ok(None)` when it cannot.
    async fn folder_size(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<Option<u64>, VfsError> {
        Ok(None)
    }

    /// Lists the provider-native revision of every entry of a directory (task 0425), for callers
    /// that detect change without comparing size and modification time.
    ///
    /// `Ok(None)` means the provider has no such revision (the default); callers then compare
    /// the size and modification time of [`Self::list`] instead.
    async fn list_revisions(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<Vec<EntryRevision>>, VfsError> {
        let _ = (location, cancellation);
        Ok(None)
    }

    /// The item-level changes below `location` since `token` (task 0425), or a baseline token
    /// when `token` is `None` (no changes are reported: the caller lists the folder itself and
    /// keeps the token for next time).
    ///
    /// `Ok(None)` means the provider has no change feed (the default); callers then list and
    /// compare [`Self::list_revisions`] or size and modification time.
    async fn changes_since(
        &self,
        location: &Location,
        token: Option<&str>,
        cancellation: CancellationToken,
    ) -> Result<Option<ChangeBatch>, VfsError> {
        let _ = (location, token, cancellation);
        Ok(None)
    }

    /// The date taken and location the provider holds for a photo, without reading its bytes
    /// (task 0426). `Ok(None)` when the provider has no such facet (the default).
    async fn photo_facet(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<Option<PhotoFacet>, VfsError> {
        let _ = (entry, cancellation);
        Ok(None)
    }

    /// Whether the provider can keep a description on the item itself (task 0428). The default
    /// is [`ItemDescriptionSupport::NotSupported`].
    async fn item_description_support(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ItemDescriptionSupport, VfsError> {
        let _ = (location, cancellation);
        Ok(ItemDescriptionSupport::NotSupported)
    }

    /// Sets the description property of an item (task 0428), unless it already has one: `true`
    /// when it was set, `false` when an existing description was left alone. Only call it after
    /// [`Self::item_description_support`] said [`ItemDescriptionSupport::Supported`].
    async fn set_item_description(
        &self,
        entry: &EntryRef,
        description: &str,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        let _ = (entry, description, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WRITE,
        })
    }

    /// Fetches detailed metadata for an entry.
    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError>;

    /// Inspects one entry without following symbolic links.
    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        let _ = (entry, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::LIST,
        })
    }

    /// Returns what identifies a file's content (size, time, revision) without reading it.
    /// Providers with a revision, or a cheaper request than [`inspect`](Self::inspect),
    /// override this; the default has no revision.
    async fn identity(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<FileIdentity, VfsError> {
        let summary = self.inspect(entry, cancellation).await?;
        Ok(FileIdentity::new(&summary, None))
    }

    /// Returns a regular file's logical byte length for operation planning.
    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        let _ = (entry, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::READ,
        })
    }

    /// Creates a child directory at a location.
    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError>;

    /// Renames or moves an entry to a destination location.
    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError>;

    /// Moves an entry only if the provider can refuse a concurrent destination collision.
    async fn rename_exclusive(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::RENAME,
        })
    }

    /// Removes an entry according to the supplied safety options.
    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError>;

    /// Deletes a tree without a separate counting pass. Providers without a single-pass
    /// implementation retain their recursive removal behavior.
    async fn remove_tree(
        &self,
        entry: &EntryRef,
        override_read_only: bool,
        cancellation: CancellationToken,
        removed: Arc<AtomicU64>,
    ) -> Result<RemoveReport, VfsError> {
        let _ = override_read_only;
        self.remove(
            entry,
            RemoveOptions {
                recursive: true,
                use_trash: false,
            },
            cancellation,
        )
        .await?;
        removed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(RemoveReport {
            removed_items: 1,
            failures: Vec::new(),
            cancelled: false,
        })
    }

    /// Whether reading `location` would first download it: a cloud placeholder such as an iCloud
    /// Drive, OneDrive Files On-Demand or Dropbox online-only file. Work the user did not ask for
    /// (thumbnails, metadata columns, indexing) skips these; an explicit open still reads, and the
    /// operating system downloads the file. Providers without placeholders keep the default.
    async fn is_online_only(&self, location: &Location) -> bool {
        let _ = location;
        false
    }

    /// Opens an entry as a streaming reader.
    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError>;

    /// Opens an entry for reading back a copy that was just written, so what is read comes from
    /// the storage and not from a cache the write filled (task 0495). Providers with such a cache
    /// (the local disk) override it; the default is [`open_read`](Self::open_read).
    async fn open_read_for_verification(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.open_read(entry, cancellation).await
    }

    /// The versions the service keeps of a file, newest first with the current one at the top
    /// (task 0507). `Ok(None)` when the provider keeps no history.
    async fn list_versions(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<Vec<crate::FileVersion>>, VfsError> {
        let _ = (file, cancellation);
        Ok(None)
    }

    /// Opens one version of a file for reading. `Ok(None)` when the provider keeps no history.
    async fn open_version(
        &self,
        file: &Location,
        version_id: &str,
        cancellation: CancellationToken,
    ) -> Result<Option<ProviderReadStream>, VfsError> {
        let _ = (file, version_id, cancellation);
        Ok(None)
    }

    /// Makes an earlier version the file's content again; the version it replaces stays in the
    /// history. `Ok(false)` when the provider keeps no history.
    async fn restore_version(
        &self,
        file: &Location,
        version_id: &str,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        let _ = (file, version_id, cancellation);
        Ok(false)
    }

    /// Creates a link that others can open the item through (task 0507). `Ok(None)` when the
    /// provider has no share links.
    async fn create_share_link(
        &self,
        item: &Location,
        request: &crate::ShareLinkRequest,
        cancellation: CancellationToken,
    ) -> Result<Option<String>, VfsError> {
        let _ = (item, request, cancellation);
        Ok(None)
    }

    /// The algorithms [`native_hash`](Self::native_hash) may answer in for this provider. A
    /// verified copy hashes its source with these while streaming. Empty when the provider keeps
    /// no hashes.
    fn native_hash_algorithms(&self) -> &'static [crate::HashAlgorithm] {
        &[]
    }

    /// A hash the provider holds for a stored file, without reading the file back (task 0495).
    /// `Ok(None)` when there is none for this file (a multipart S3 upload, a server that does not
    /// compute one); the caller then reads the copy back instead.
    async fn native_hash(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<crate::NativeHash>, VfsError> {
        let _ = (file, cancellation);
        Ok(None)
    }

    /// The SHA-256 of a file, computed now by the server from the bytes it stores, so that a
    /// checksum job need not transfer the file (task 0495). Unlike
    /// [`native_hash`](Self::native_hash) this is never a hash recorded at upload time.
    /// `Ok(None)` when the server cannot; the caller then streams the file.
    async fn compute_sha256_on_server(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<Vec<u8>>, VfsError> {
        let _ = (file, cancellation);
        Ok(None)
    }

    /// Opens a bounded byte range of an entry as a streaming reader (task 0088), for random-access
    /// consumers such as a large-file viewer that must not read from the start of the file to
    /// reach an arbitrary offset.
    ///
    /// `length` bounds how many bytes the returned stream yields; `None` reads to the end of the
    /// entry. The default implementation reports [`ProviderCapabilities::RANDOM_ACCESS`] as
    /// unsupported; callers without that capability may fall back to skip-reading through
    /// [`Self::open_read`] instead (a documented reduced-capability path, see task 0088).
    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        let _ = (entry, offset, length, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::RANDOM_ACCESS,
        })
    }

    /// Returns a downscaled copy of an image without reading the original (task 0424), held in
    /// memory and bounded by `request`.
    ///
    /// `Ok(None)` means this item has no reduced copy (the caller falls back to reading and
    /// downscaling the bytes itself). Providers that set
    /// [`ProviderCapabilities::NATIVE_PREVIEW`] override this; the default reports that
    /// capability as unsupported.
    async fn read_preview(
        &self,
        entry: &EntryRef,
        request: PreviewRequest,
        cancellation: CancellationToken,
    ) -> Result<Option<ProviderPreview>, VfsError> {
        let _ = (entry, request, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::NATIVE_PREVIEW,
        })
    }

    /// Opens a destination as a streaming writer.
    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError>;

    /// Opens an existing private partial destination for writing at `offset`, without
    /// truncating it (task 0303).
    ///
    /// Only providers that advertise [`crate::TransferCapabilities::random_write`] implement this;
    /// everyone else reports `UnsupportedCapability`, and the caller restarts the transfer. The
    /// partial must already exist (a missing one is `NotFound`) and its length must be exactly
    /// `offset`: a shorter partial would leave a hole, and a longer one would keep a stale tail
    /// past the end of what is written, either of which publishes a corrupt file. The caller is
    /// responsible for proving the first `offset` bytes are the right ones before it appends.
    async fn open_write_at(
        &self,
        partial: &Location,
        offset: u64,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        let _ = (partial, offset, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WRITE,
        })
    }

    /// Shortens a file to `len` bytes (task 0510: undoing a resumed copy). Only providers that
    /// advertise [`crate::TransferCapabilities::random_write`] implement it; everyone else reports
    /// `UnsupportedCapability`. A file already `len` bytes or shorter is left alone.
    async fn truncate(
        &self,
        file: &Location,
        len: u64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let _ = (file, len, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WRITE,
        })
    }

    /// Opens a destination as a streaming writer when the caller already
    /// knows the exact final size of the data it is about to write (task
    /// 0110), for example the operation engine copying a source whose
    /// `file_size` was already read during planning.
    ///
    /// Knowing the size upfront lets providers whose native upload protocol
    /// requires it declared in advance (for example Microsoft Graph's
    /// resumable upload sessions, where every chunk's `Content-Range` header
    /// must state the total) drive a real bounded-memory, resumable upload
    /// instead of buffering the whole payload or refusing the request. The
    /// default forwards to [`Self::open_write`] and ignores `expected_size`,
    /// which is exactly correct for every provider whose native write path
    /// does not need the size ahead of time (the local filesystem, SFTP,
    /// FTP, WebDAV, S3): this method exists purely as an optional,
    /// backward-compatible extension point, not a second write path every
    /// provider must reason about.
    async fn open_write_sized(
        &self,
        destination: &Location,
        options: WriteOptions,
        expected_size: u64,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        let _ = expected_size;
        self.open_write(destination, options, cancellation).await
    }

    /// Attempts a provider-native clone into a private temporary destination.
    ///
    /// `false` requests the caller's streaming fallback without exposing a destination.
    async fn server_side_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        let _ = (source, temporary, cancellation);
        Ok(false)
    }

    /// [`Self::server_side_copy`] that reports bytes and honours pause through `control` while it
    /// runs (task 0492). Providers whose native copy can show progress override this; the default
    /// has none and simply delegates.
    async fn server_side_copy_controlled(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
        control: std::sync::Arc<crate::CopyControl>,
    ) -> Result<bool, VfsError> {
        let _ = control;
        self.server_side_copy(source, temporary, cancellation).await
    }

    /// Atomically publishes a completed temporary copy and applies supported source metadata.
    async fn commit_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let _ = (source, temporary, destination, options, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WRITE,
        })
    }

    /// Removes a provider-private temporary copy after failure or cancellation.
    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let _ = (temporary, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WRITE,
        })
    }

    /// Copies a symbolic link itself rather than following its target.
    async fn copy_symlink(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let _ = (source, destination, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WRITE,
        })
    }

    /// Creates a symbolic link at `link` storing `target` verbatim. The target text may be
    /// relative to the link's parent and is never resolved or dereferenced. `target_is_directory`
    /// selects the Windows directory-link flavour and is ignored where links are untyped.
    async fn create_symlink(
        &self,
        link: &Location,
        target: &str,
        target_is_directory: bool,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let _ = (link, target, target_is_directory, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::CREATE_SYMLINK,
        })
    }

    /// Creates an NTFS directory junction at `link` pointing at the absolute directory `target`.
    async fn create_junction(
        &self,
        link: &Location,
        target: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let _ = (link, target, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::CREATE_JUNCTION,
        })
    }

    /// Resolves a symbolic link for an explicit copy-target request.
    async fn resolve_symlink(
        &self,
        source: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        let _ = (source, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::READ,
        })
    }

    /// Applies supported timestamps and permissions from one entry to another.
    async fn preserve_metadata(
        &self,
        source: &EntryRef,
        destination: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let _ = (source, destination, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::SET_TIMESTAMPS,
        })
    }

    /// Carries what a copy within this provider loses by streaming the bytes: extended
    /// attributes, the creation time, access control lists, alternate streams (task 0494).
    /// Called once the copy is published (for a folder, after its contents). What cannot be
    /// carried is returned, never an error: the copy is complete without it.
    async fn carry_metadata(
        &self,
        source: &EntryRef,
        destination: &EntryRef,
        options: CarryOptions,
        cancellation: CancellationToken,
    ) -> Result<Vec<MetadataLoss>, VfsError> {
        let _ = (source, destination, options, cancellation);
        Ok(Vec::new())
    }

    /// Flushes a published file and its directory entry to stable storage, so that a move may
    /// remove its source (task 0491). Providers whose writes are durable once acknowledged, or
    /// that offer no way to ask, keep the default.
    async fn make_durable(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let _ = (location, cancellation);
        Ok(())
    }

    /// Sets an entry's modification (and access) time, in Unix seconds, so a copy that crossed
    /// providers keeps the source's date (task 0494). A provider that cannot (or whose server
    /// does not understand the request) answers [`VfsError::UnsupportedCapability`]; the copy
    /// then simply keeps the time the destination gave the file.
    async fn set_modified_time(
        &self,
        entry: &EntryRef,
        modified_unix_seconds: i64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let _ = (entry, modified_unix_seconds, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::SET_TIMESTAMPS,
        })
    }

    /// Reports which permission, ownership and attribute edits a location accepts (task 0258).
    ///
    /// The default supports none; providers advertising
    /// [`ProviderCapabilities::SET_PERMISSIONS`] override this together with
    /// [`Self::read_attributes`] and [`Self::change_attributes`].
    fn attribute_support(&self, location: &Location) -> Result<AttributeSupport, VfsError> {
        let _ = location;
        Ok(AttributeSupport::default())
    }

    /// Reads the editable attribute state of an entry without following a symbolic link.
    async fn read_attributes(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<AttributeSnapshot, VfsError> {
        let _ = (entry, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::SET_PERMISSIONS,
        })
    }

    /// Applies a permission, ownership or attribute change to one entry. Symbolic links are never
    /// followed: providers refuse them with [`VfsError::UnsupportedCapability`].
    async fn change_attributes(
        &self,
        entry: &EntryRef,
        change: AttributeChange,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let _ = (entry, change, cancellation);
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::SET_PERMISSIONS,
        })
    }

    /// Reports whether an atomic rename can span the two locations.
    async fn same_filesystem(
        &self,
        source: &EntryRef,
        destination_directory: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        let _ = (source, destination_directory, cancellation);
        Ok(false)
    }

    /// Returns bytes available to an unprivileged writer, or `None` when the
    /// provider or remote server cannot report filesystem capacity.
    async fn available_space(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<u64>, VfsError> {
        let _ = (location, cancellation);
        Ok(None)
    }

    /// Watches a location for incremental directory changes.
    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError>;
}
