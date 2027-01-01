//! The `FileManagerService` capabilities for files.

use super::*;

impl FileManagerService {
    /// Downloads a cloud placeholder's content by reading it (task 0164, phase 2). Local entries
    /// are not read. Folders are rejected.
    pub async fn hydrate_entry(
        &self,
        location: &Location,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_transport_dto::HydrationOutcomeDto, ApplicationError> {
        crate::files::hydration::hydrate(&self.providers, location, cancellation).await
    }

    /// Draws a website icon set into a `favicon` folder (task 0569).
    pub async fn create_favicon(
        &self,
        request: fm_transport_dto::CreateFaviconRequestDto,
    ) -> Result<fm_transport_dto::CreateFaviconResponseDto, ApplicationError> {
        crate::media::favicon::create_favicon(&self.providers, request).await
    }

    /// Creates a file with the given content; refuses to replace one (task 0567).
    pub async fn create_file_with_content(
        &self,
        request: fm_transport_dto::CreateFileWithContentRequestDto,
    ) -> Result<(), ApplicationError> {
        let location = Location::from(request.location);
        crate::files::new_file::create_with_content(
            &self.providers,
            &location,
            &request.data_base64,
        )
        .await
    }

    /// Keeps a OneDrive file on this device (task 0164, phase 4).
    pub async fn keep_downloaded(&self, location: &Location) -> Result<(), ApplicationError> {
        crate::files::hydration::keep_downloaded(
            &self.providers,
            Arc::clone(&self.platform),
            location,
        )
        .await
    }

    /// Frees the local copy of an iCloud Drive file, keeping it in the cloud (task 0164, phase 3).
    /// Anything else is rejected before the platform is asked.
    pub async fn free_local_copy(&self, location: &Location) -> Result<(), ApplicationError> {
        crate::files::hydration::free_local_copy(
            &self.providers,
            Arc::clone(&self.platform),
            location,
        )
        .await
    }

    /// Generates (or reuses a cached) downscaled preview for an image or
    /// CBZ/CBR comic archive entry (task 0134). `size` must be `"small"`,
    /// `"medium"` or `"large"`. Every unsupported/oversized/undecodable
    /// input is reported as [`ApplicationError::NotFound`], matching
    /// [`Self::file_icon`]'s convention - the frontend falls back to the
    /// generic type icon rather than treating it as a hard error.
    pub async fn thumbnail(&self, uri: &str, size: &str) -> Result<Vec<u8>, ApplicationError> {
        let location = Location::parse(uri)
            .map_err(|error| ApplicationError::InvalidRequest(format!("invalid `uri`: {error}")))?;
        let size = fm_metadata::ThumbnailSize::parse(size).ok_or_else(|| {
            ApplicationError::InvalidRequest(format!(
                "invalid `size`: must be `small`, `medium` or `large`, got {size:?}"
            ))
        })?;
        let thumbnail = self
            .thumbnails
            .thumbnail(&self.providers, &location, size)
            .await?;
        Ok(thumbnail.bytes)
    }

    /// [`Self::thumbnail`] that [`Self::cancel_thumbnail`] can stop, for a host whose requests
    /// cannot simply be dropped (the desktop's commands).
    ///
    /// # Errors
    ///
    /// As [`Self::thumbnail`], and [`ApplicationError::OperationCancelled`] when cancelled.
    pub async fn thumbnail_for_request(
        &self,
        uri: &str,
        size: &str,
        request_id: Option<Uuid>,
    ) -> Result<Vec<u8>, ApplicationError> {
        let work = self.thumbnail(uri, size);
        match request_id {
            Some(id) => self
                .thumbnail_requests
                .run(id, work)
                .await
                .unwrap_or(Err(ApplicationError::OperationCancelled)),
            None => work.await,
        }
    }

    /// Stops a [`Self::thumbnail_for_request`] whose tile is no longer wanted.
    pub fn cancel_thumbnail(&self, request_id: Uuid) {
        self.thumbnail_requests.cancel(request_id);
    }

    /// A JPEG, PNG or WebP copy of a picture the client cannot decode itself (task 0502), at
    /// most `max_px` long or in full size.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::InvalidRequest`] for a bad location, size, format or kind of file,
    /// [`ApplicationError::NotFound`] when the picture cannot be drawn.
    pub async fn image_rendition(
        &self,
        uri: &str,
        max_px: Option<u32>,
        format: &str,
    ) -> Result<Vec<u8>, ApplicationError> {
        let location = Location::parse(uri)
            .map_err(|error| ApplicationError::InvalidRequest(format!("invalid `uri`: {error}")))?;
        let format = fm_metadata::RenditionFormat::parse(format).ok_or_else(|| {
            ApplicationError::InvalidRequest(format!(
                "invalid `format`: must be `jpeg`, `png` or `webp`, got {format:?}"
            ))
        })?;
        self.renditions
            .render(&self.providers, &location, max_px, format)
            .await
    }

    /// [`Self::image_rendition`] that [`Self::cancel_thumbnail`] can stop.
    ///
    /// # Errors
    ///
    /// As [`Self::image_rendition`], and [`ApplicationError::OperationCancelled`] when cancelled.
    pub async fn image_rendition_for_request(
        &self,
        uri: &str,
        max_px: Option<u32>,
        format: &str,
        request_id: Option<Uuid>,
    ) -> Result<Vec<u8>, ApplicationError> {
        let work = self.image_rendition(uri, max_px, format);
        match request_id {
            Some(id) => self
                .thumbnail_requests
                .run(id, work)
                .await
                .unwrap_or(Err(ApplicationError::OperationCancelled)),
            None => work.await,
        }
    }

    /// Deletes every cached thumbnail; tiles are made again when scrolled into view.
    ///
    /// # Errors
    ///
    /// Never fails today; it returns a result so hosts treat it like other settings actions.
    pub fn clear_thumbnail_cache(&self) -> Result<(), ApplicationError> {
        self.thumbnails.clear_cache();
        Ok(())
    }

    /// Templates for "New file from template" across app, folder and plugin sources (task 0312).
    #[must_use]
    pub fn list_file_templates(&self) -> Vec<fm_transport_dto::FileTemplateEntryDto> {
        let (file_templates, template_folder) = {
            let settings = self
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            (
                settings.file_templates.clone(),
                settings.template_folder.clone(),
            )
        };
        crate::files::file_templates::catalog(
            &file_templates,
            template_folder.as_deref(),
            self.plugin_manager.plugin_file_templates(),
        )
    }

    /// Supplies an archive credential to the backend-session cache.
    ///
    /// The secret is passed directly to the provider and is never added to operation history or
    /// an event payload.
    pub async fn cache_archive_password(
        &self,
        request: fm_transport_dto::ArchiveCredentialRequestDto,
    ) -> Result<(), ApplicationError> {
        let location = Location::from(request.location);
        self.archive_provider
            .cache_password(&location, request.password.clone())
            .map_err(ApplicationError::from)?;
        if request.remember {
            let archive =
                ArchiveFileSystemProvider::local_archive_file(&location).ok_or_else(|| {
                    ApplicationError::InvalidRequest(
                        "only an archive on this computer can have its password remembered"
                            .to_owned(),
                    )
                })?;
            self.archive_passwords
                .remember(&archive, &request.password)
                .await?;
        }
        Ok(())
    }

    /// Hands the password remembered for an archive (task 0498) to the archive provider, so a
    /// challenge for it can be answered without asking. `applied` is false when nothing is
    /// remembered, the archive changed since, or it is not a local file.
    pub async fn use_remembered_archive_password(
        &self,
        request: fm_transport_dto::RememberedArchivePasswordRequestDto,
    ) -> Result<fm_transport_dto::RememberedArchivePasswordDto, ApplicationError> {
        let location = Location::from(request.location);
        let Some(archive) = ArchiveFileSystemProvider::local_archive_file(&location) else {
            return Ok(fm_transport_dto::RememberedArchivePasswordDto { applied: false });
        };
        let Some(password) = self.archive_passwords.recall(&archive).await else {
            return Ok(fm_transport_dto::RememberedArchivePasswordDto { applied: false });
        };
        self.archive_provider
            .cache_password(&location, password.to_string())
            .map_err(ApplicationError::from)?;
        Ok(fm_transport_dto::RememberedArchivePasswordDto { applied: true })
    }

    /// Nested archives with changes that still have to be written back to their container.
    pub fn archive_edits(&self) -> Vec<fm_transport_dto::ArchiveEditDto> {
        self.archive_provider
            .pending_edits()
            .into_iter()
            .map(|edit| fm_transport_dto::ArchiveEditDto {
                location: edit.root.into(),
                name: edit.name,
            })
            .collect()
    }

    /// Writes a nested archive's pending changes into its containing archive, or discards them.
    pub async fn resolve_archive_edit(
        &self,
        request: fm_transport_dto::ResolveArchiveEditRequestDto,
    ) -> Result<(), ApplicationError> {
        let root = Location::from(request.location);
        if request.commit {
            self.archive_provider
                .commit_edit(&root)
                .await
                .map_err(ApplicationError::from)
        } else {
            self.archive_provider.discard_edit(&root);
            Ok(())
        }
    }

    /// Lists one page of a directory.
    ///
    /// Listing deliberately reports *nothing* to the semantic library. A
    /// successful listing proves only that a path can be read, and a path is
    /// not an identity: after a directory is deleted and another one is
    /// created at the same place, listing it succeeds exactly as before. A
    /// quarantined root must therefore stay quarantined until a provider
    /// capability supplies a verified stable entry and volume identity, which
    /// the directory APIs do not yet expose. Task 0182 owns that scheduled
    /// reconciliation and calls
    /// [`semantic_library_observe_root_identity`](Self::semantic_library_observe_root_identity)
    /// with real observations.
    pub async fn list_directory(
        &self,
        request: ListDirectoryRequest,
    ) -> Result<DirectorySnapshotDto, ApplicationError> {
        let snapshot = self.directories.list(request).await?;
        Ok(self.enrich_snapshot(snapshot).await)
    }

    /// Lists the immediate child directories of a location, for the directory-tree sidebar (task
    /// 0139). Not bound to a pane, unlike [`list_directory`](Self::list_directory).
    pub async fn list_directory_children(
        &self,
        request: fm_transport_dto::ListDirectoryChildrenRequest,
    ) -> Result<Vec<fm_transport_dto::EntrySummaryDto>, ApplicationError> {
        let location = request.location.into();
        let entries = self
            .directories
            .list_children(&location, request.show_hidden)
            .await?;
        Ok(entries.into_iter().map(Into::into).collect())
    }

    /// Refreshes a directory using the same options as a listing.
    pub async fn refresh_directory(
        &self,
        request: ListDirectoryRequest,
    ) -> Result<DirectorySnapshotDto, ApplicationError> {
        let snapshot = self.directories.refresh(request).await?;
        Ok(self.enrich_snapshot(snapshot).await)
    }

    /// Navigates a pane and lists its first page.
    pub async fn navigate_pane(
        &self,
        request: NavigateRequest,
    ) -> Result<DirectorySnapshotDto, ApplicationError> {
        let snapshot = self.directories.navigate(request).await?;
        Ok(self.enrich_snapshot(snapshot).await)
    }

    /// Watches the folders a workspace's directory tree shows open (task 0517).
    pub async fn set_directory_watches(
        &self,
        request: SetDirectoryWatchesRequest,
    ) -> Result<(), ApplicationError> {
        self.workspaces.load(request.workspace_id.into()).await?;
        self.directories
            .set_tree_watches(
                fm_domain::WorkspaceId::from(request.workspace_id),
                request.locations.into_iter().map(Into::into).collect(),
            )
            .await;
        Ok(())
    }

    /// Stops every directory tree's watches, once no client is left to hear them.
    pub async fn clear_directory_watches(&self) {
        self.directories.clear_tree_watches().await;
    }

    /// Marks whether a pane is currently in the foreground, so a
    /// poll-tracked directory watch can poll less often while backgrounded
    /// (task 0109).
    pub async fn set_pane_activity(
        &self,
        request: SetPaneActivityRequest,
    ) -> Result<(), ApplicationError> {
        self.directories
            .set_pane_activity(PaneId::from(request.pane_id), request.active)
            .await
    }

    /// Converts a domain snapshot to its wire DTO, attaching the backing
    /// volume's total/available capacity (task 0096) when the platform
    /// adapter and location support it.
    pub(super) async fn enrich_snapshot(
        &self,
        snapshot: DirectorySnapshot,
    ) -> DirectorySnapshotDto {
        let snapshot = super::volume_sets::fold_volume_sets(snapshot).await;
        let volume_capacity = volume_capacity(&self.platform, &snapshot.location).await;
        let view_remembered = {
            let settings = self
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            settings.remember_folder_views && settings.folder_view(&snapshot.location).is_some()
        };
        DirectorySnapshotDto {
            volume_capacity,
            view_remembered,
            ..DirectorySnapshotDto::from(snapshot)
        }
    }

    /// Fetches detailed metadata for one entry.
    pub async fn get_entry_metadata(
        &self,
        request: EntryMetadataRequest,
    ) -> Result<EntryMetadata, ApplicationError> {
        self.directories.metadata(request).await
    }

    /// Reads one bounded chunk of a file's raw bytes, for the in-app large
    /// file viewer (task 0088).
    pub async fn read_file_range(
        &self,
        request: ReadFileRangeRequestDto,
    ) -> Result<ReadFileRangeResponseDto, ApplicationError> {
        content_streaming::read_file_range(&self.providers, request).await
    }

    /// Opens a seekable byte range of a file for streaming to `<audio>`/`<video>` elements
    /// (task 0260). Hosts translate the result into `206`/`200`/`416` responses.
    pub async fn open_media_range(
        &self,
        request: crate::media::media_stream::MediaRangeRequest,
    ) -> Result<crate::media::media_stream::MediaOutcome, ApplicationError> {
        crate::media::media_stream::open_media_range(&self.providers, request).await
    }

    /// Lists the files a ZIP download of `roots` contains (task 0527).
    pub async fn list_download_entries(
        &self,
        roots: &[Location],
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<Vec<crate::files::download_tree::DownloadEntry>, ApplicationError> {
        crate::files::download_tree::collect_download_entries(&self.providers, roots, cancellation)
            .await
    }

    /// Opens a bounded, provider-neutral semantic DOCX preview session.
    pub async fn open_docx_preview(
        &self,
        request: fm_transport_dto::OpenDocxPreviewRequestDto,
    ) -> Result<fm_transport_dto::OpenDocxPreviewResponseDto, ApplicationError> {
        self.docx_preview.open(request).await
    }

    /// Reads one bounded embedded image from a DOCX preview session.
    pub async fn read_docx_preview_resource(
        &self,
        request: fm_transport_dto::ReadDocxPreviewResourceRequestDto,
    ) -> Result<fm_transport_dto::ReadDocxPreviewResourceResponseDto, ApplicationError> {
        self.docx_preview.read_resource(request).await
    }

    /// Cancels and releases a DOCX preview session.
    pub async fn close_docx_preview(
        &self,
        request: fm_transport_dto::DocxPreviewSessionRequestDto,
    ) -> Result<(), ApplicationError> {
        self.docx_preview.close(request).await
    }

    /// Opens a bounded, provider-neutral rendered PowerPoint preview session.
    pub async fn open_pptx_preview(
        &self,
        request: fm_transport_dto::OpenPptxPreviewRequestDto,
    ) -> Result<fm_transport_dto::OpenPptxPreviewResponseDto, ApplicationError> {
        self.pptx_preview.open(request).await
    }

    /// Reads one bounded byte range from a rendered PowerPoint PDF.
    pub async fn read_pptx_preview_pdf(
        &self,
        request: fm_transport_dto::ReadPptxPreviewPdfRequestDto,
    ) -> Result<fm_transport_dto::ReadFileRangeResponseDto, ApplicationError> {
        self.pptx_preview.read_pdf(request).await
    }

    /// Cancels and releases a PPTX preview session.
    pub async fn close_pptx_preview(
        &self,
        request: fm_transport_dto::PptxPreviewSessionRequestDto,
    ) -> Result<(), ApplicationError> {
        self.pptx_preview.close(request).await
    }

    /// Opens a bounded, provider-neutral read-only structured-data session.
    pub async fn open_structured_view(
        &self,
        request: fm_transport_dto::OpenStructuredViewRequestDto,
    ) -> Result<fm_transport_dto::OpenStructuredViewResponseDto, ApplicationError> {
        self.structured_view.open(request).await
    }

    /// Returns incremental indexing progress for a structured-data session.
    pub async fn structured_view_status(
        &self,
        request: fm_transport_dto::StructuredViewSessionRequestDto,
    ) -> Result<fm_transport_dto::StructuredViewStatusDto, ApplicationError> {
        self.structured_view.status(request).await
    }

    /// Applies delimiter/header overrides without reopening the source.
    pub async fn update_structured_view(
        &self,
        request: fm_transport_dto::UpdateStructuredViewRequestDto,
    ) -> Result<fm_transport_dto::OpenStructuredViewResponseDto, ApplicationError> {
        self.structured_view.update(request).await
    }

    /// Reads one bounded logical-record page from a structured-data session.
    pub async fn read_structured_rows(
        &self,
        request: fm_transport_dto::ReadStructuredRowsRequestDto,
    ) -> Result<fm_transport_dto::ReadStructuredRowsResponseDto, ApplicationError> {
        self.structured_view.read_rows(request).await
    }

    /// Reads one bounded raw JSON window and its token spans.
    pub async fn read_structured_json_window(
        &self,
        request: fm_transport_dto::ReadStructuredJsonWindowRequestDto,
    ) -> Result<fm_transport_dto::ReadStructuredJsonWindowResponseDto, ApplicationError> {
        self.structured_view.read_json_window(request).await
    }

    /// Searches indexed table records with a bounded continuation cursor.
    pub async fn search_structured_rows(
        &self,
        request: fm_transport_dto::SearchStructuredRowsRequestDto,
    ) -> Result<fm_transport_dto::SearchStructuredRowsResponseDto, ApplicationError> {
        self.structured_view.search_rows(request).await
    }

    /// Cancels indexing and drops every cache/checkpoint owned by the session.
    pub async fn close_structured_view(
        &self,
        request: fm_transport_dto::StructuredViewSessionRequestDto,
    ) -> Result<(), ApplicationError> {
        self.structured_view.close(request).await
    }

    /// Opens a read-only SQLite database viewer session (task 0251).
    pub async fn open_sqlite_view(
        &self,
        request: fm_transport_dto::OpenSqliteViewRequestDto,
    ) -> Result<fm_transport_dto::OpenSqliteViewResponseDto, ApplicationError> {
        self.sqlite_view.open(request).await
    }

    /// Reads one bounded page of a table, view or read-only SQL result.
    pub async fn query_sqlite_view(
        &self,
        request: fm_transport_dto::QuerySqliteViewRequestDto,
    ) -> Result<fm_transport_dto::QuerySqliteViewResponseDto, ApplicationError> {
        self.sqlite_view.query(request).await
    }

    /// Closes a SQLite viewer session and deletes any temporary copy.
    pub async fn close_sqlite_view(
        &self,
        request: fm_transport_dto::SqliteViewSessionRequestDto,
    ) -> Result<(), ApplicationError> {
        self.sqlite_view.close(request).await
    }

    /// Diffs two files read-only: a line diff for text, first differing offset for binary
    /// (task 0256).
    pub async fn diff_files(
        &self,
        request: fm_transport_dto::DiffFilesRequestDto,
    ) -> Result<fm_transport_dto::DiffFilesResponseDto, ApplicationError> {
        self.file_diff.diff(request, self.diff_limit_bytes()).await
    }

    /// Further rows of a windowed diff.
    pub async fn diff_rows(
        &self,
        request: fm_transport_dto::DiffRowsRequestDto,
    ) -> Result<fm_transport_dto::DiffRowsResponseDto, ApplicationError> {
        self.file_diff.rows(request).await
    }

    /// Releases a windowed diff.
    pub fn close_diff(&self, request: fm_transport_dto::CloseDiffRequestDto) {
        self.file_diff.close(request);
    }

    /// The largest text file that is compared, from the settings.
    fn diff_limit_bytes(&self) -> u64 {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        u64::from(settings.diff_max_file_mb) * 1024 * 1024
    }

    /// The largest file the in-app editor opens or writes, from the settings.
    fn editor_limit_bytes(&self) -> u64 {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        u64::from(settings.editor_max_file_mb) * 1024 * 1024
    }

    /// Loads a complete text file only when it fits the bounded editor budget.
    pub async fn load_editable_file(
        &self,
        request: fm_transport_dto::LoadEditableFileRequestDto,
    ) -> Result<fm_transport_dto::LoadEditableFileResponseDto, ApplicationError> {
        self.editor.load(request, self.editor_limit_bytes()).await
    }

    /// Safely replaces editable content through a sibling temporary file and optimistic revision.
    pub async fn save_editable_file(
        &self,
        request: fm_transport_dto::SaveEditableFileRequestDto,
    ) -> Result<fm_transport_dto::SaveEditableFileResponseDto, ApplicationError> {
        self.editor.save(request, self.editor_limit_bytes()).await
    }

    /// Searches a single file's content for a substring or regex, for the
    /// in-app large file viewer (task 0088). Only requires
    /// [`ProviderCapabilities::READ`], so it works for every provider.
    pub async fn search_in_file(
        &self,
        request: SearchInFileRequestDto,
    ) -> Result<SearchInFileResponseDto, ApplicationError> {
        content_streaming::search_in_file(&self.providers, request).await
    }

    /// Recursively sums a directory's total size (task 0071), for the Total Commander-style
    /// "press a key on a folder to see how much space it consumes" behaviour. Provider-agnostic -
    /// works for any location whose provider reports `ProviderCapabilities::LIST`.
    pub async fn calculate_folder_size(
        &self,
        request: fm_transport_dto::CalculateFolderSizeRequestDto,
    ) -> Result<fm_transport_dto::CalculateFolderSizeResponseDto, ApplicationError> {
        crate::files::folder_size::calculate_folder_size(&self.providers, request.location.into())
            .await
    }

    /// Checks a batch rename before it runs (task 0524).
    pub async fn validate_rename_batch(
        &self,
        request: fm_transport_dto::ValidateRenameBatchRequestDto,
    ) -> Result<fm_transport_dto::ValidateRenameBatchResponseDto, ApplicationError> {
        crate::operations::operation_planner::validate_rename_batch(&self.providers, request).await
    }

    /// Lists the earlier copies of a file or folder that the storage layer keeps (task 0534).
    pub async fn previous_versions(
        &self,
        request: fm_transport_dto::PreviousVersionsRequestDto,
    ) -> Result<fm_transport_dto::PreviousVersionsResponseDto, ApplicationError> {
        crate::files::previous_versions::previous_versions(
            &self.providers,
            request.location.into(),
            fm_vfs_local::backups::all_versions,
        )
        .await
    }

    /// Creates a share link for a file or folder on a storage service (task 0507).
    pub async fn create_share_link(
        &self,
        request: fm_transport_dto::CreateShareLinkRequestDto,
    ) -> Result<fm_transport_dto::ShareLinkDto, ApplicationError> {
        crate::files::share_link::create_share_link(&self.providers, request).await
    }

    /// Puts an earlier version of a file or folder back (tasks 0507, 0534).
    pub async fn restore_previous_version(
        &self,
        request: fm_transport_dto::PreviousVersionTargetDto,
    ) -> Result<(), ApplicationError> {
        let copy_back = crate::files::previous_versions::restore_version(
            &self.providers,
            &self.platform,
            request.location.into(),
            &request.version_id,
            fm_vfs_local::backups::all_versions,
        )
        .await?;
        if let Some(operation) = copy_back {
            self.start_operation(operation, None)?;
        }
        Ok(())
    }

    /// Removes what viewing earlier versions left behind: downloaded copies and mounted
    /// snapshots. Hosts call it on shutdown.
    pub fn release_version_resources(&self) {
        crate::files::previous_versions::discard_opened_versions(
            &crate::files::previous_versions::opened_versions_directory(),
        );
        fm_vfs_local::backups::release_mounted_snapshots();
    }

    /// Downloads a service's version of a file so it can be viewed or compared (task 0534).
    pub async fn open_previous_version(
        &self,
        request: fm_transport_dto::PreviousVersionTargetDto,
    ) -> Result<fm_transport_dto::EntrySummaryDto, ApplicationError> {
        let copy = crate::files::previous_versions::open_version_copy(
            &self.providers,
            request.location.into(),
            &request.version_id,
            &crate::files::previous_versions::opened_versions_directory(),
        )
        .await?;
        crate::files::link_operation::resolve_link_target(&self.providers, &copy)
            .await
            .map(fm_transport_dto::EntrySummaryDto::from)
    }

    /// Saves an earlier version of a file as a new file beside it (tasks 0507, 0534).
    pub async fn save_previous_version_copy(
        &self,
        request: fm_transport_dto::PreviousVersionTargetDto,
    ) -> Result<fm_transport_dto::SavedVersionCopyDto, ApplicationError> {
        let copy = crate::files::previous_versions::save_version_copy(
            &self.providers,
            request.location.into(),
            &request.version_id,
            fm_vfs_local::backups::all_versions,
        )
        .await?;
        Ok(fm_transport_dto::SavedVersionCopyDto {
            location: copy.into(),
        })
    }

    /// Summarizes an archive through its virtual root, reusing the provider-neutral directory
    /// walker for entry counts and uncompressed bytes.
    pub async fn archive_summary(
        &self,
        request: ArchiveSummaryRequestDto,
    ) -> Result<ArchiveSummaryResponseDto, ApplicationError> {
        crate::media::archive_summary::calculate_archive_summary(
            &self.providers,
            &self.archive_provider,
            request.location.into(),
        )
        .await
    }

    /// Builds a bounded hierarchical disk-usage tree for one local directory on a blocking
    /// worker, leaving the async host runtime responsive while the scan traverses. Delegates to
    /// [`DiskUsageCoordinator`] so the scan is cancellable and its `scan_id` is rejected if
    /// already running.
    pub async fn scan_disk_usage(
        &self,
        request: fm_transport_dto::ScanDiskUsageRequestDto,
    ) -> Result<fm_transport_dto::ScanDiskUsageResponseDto, ApplicationError> {
        let budget = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remote_scan_listing_budget;
        self.disk_usage
            .scan_disk_usage(request, usize::try_from(budget).unwrap_or(usize::MAX))
            .await
    }

    /// Runs one event-driven disk-usage job. The host owns task spawning because Tauri and Axum
    /// enter different async runtimes; progress, completion, and failure remain transport-neutral.
    pub async fn run_disk_usage_job(&self, request: fm_transport_dto::ScanDiskUsageRequestDto) {
        let workspace_id = request.workspace_id;
        let scan_id = request.scan_id;
        if let Err(error) = self.scan_disk_usage(request).await {
            let error = error.into_dto(Uuid::new_v4());
            let code = match serde_json::to_value(error.code) {
                Ok(serde_json::Value::String(code)) => code,
                _ => "internal".to_owned(),
            };
            self.events.publish(
                EventAudience::Workspace(workspace_id.into()),
                BackendEventPayload::DiskUsageFailed {
                    scan_id,
                    code,
                    message: error.message,
                    details: error.details,
                },
            );
        }
    }

    /// Cancels a disk-usage scan idempotently, including when cancellation reaches the service just
    /// before the matching scan registration.
    pub fn cancel_disk_usage(&self, scan_id: Uuid) -> Result<(), ApplicationError> {
        self.disk_usage.cancel_disk_usage(scan_id)
    }

    /// Keeps a finished disk-usage scan for later comparison (task 0516).
    pub async fn save_disk_usage_scan(
        &self,
        request: fm_transport_dto::SaveDiskUsageScanRequestDto,
    ) -> Result<fm_transport_dto::SavedDiskUsageScanDto, ApplicationError> {
        let result = self.disk_usage.finished(request.scan_id)?;
        let scans = self.saved_scans.clone();
        tokio::task::spawn_blocking(move || scans.save(&result))
            .await
            .map_err(|_| ApplicationError::Internal)?
    }

    /// The scans saved for a folder, newest first (task 0516).
    pub async fn list_saved_disk_usage_scans(
        &self,
        request: fm_transport_dto::ListSavedDiskUsageScansRequestDto,
    ) -> Result<fm_transport_dto::ListSavedDiskUsageScansResponseDto, ApplicationError> {
        let scans = self.saved_scans.clone();
        tokio::task::spawn_blocking(move || scans.list(&request.location))
            .await
            .map_err(|_| ApplicationError::Internal)?
            .map(|scans| fm_transport_dto::ListSavedDiskUsageScansResponseDto { scans })
    }

    /// Removes one saved scan (task 0516).
    pub async fn delete_saved_disk_usage_scan(
        &self,
        request: fm_transport_dto::DeleteSavedDiskUsageScanRequestDto,
    ) -> Result<(), ApplicationError> {
        let scans = self.saved_scans.clone();
        tokio::task::spawn_blocking(move || scans.delete(request.id))
            .await
            .map_err(|_| ApplicationError::Internal)?
    }

    /// Compares a finished scan with a saved one (task 0516).
    pub async fn compare_disk_usage_scan(
        &self,
        request: fm_transport_dto::CompareDiskUsageScanRequestDto,
    ) -> Result<fm_transport_dto::CompareDiskUsageScanResponseDto, ApplicationError> {
        let result = self.disk_usage.finished(request.scan_id)?;
        let scans = self.saved_scans.clone();
        tokio::task::spawn_blocking(move || scans.compare(request.saved_id, &result))
            .await
            .map_err(|_| ApplicationError::Internal)?
    }

    /// Scans a `.app` bundle's well-known related-file locations (task 0148:
    /// `Application Support`, `Caches`, `Preferences`, `Saved Application
    /// State`, `LaunchAgents`, `Logs`), for the user to review before
    /// anything is deleted. Read-only - dispatched directly to the platform
    /// adapter like `core.revealInSystemFileManager`/`core.openTerminal`
    /// (task 0061), never through the operation engine. Deletion itself
    /// reuses the existing `start_operation`/Trash path once the caller has
    /// picked which discovered candidates to remove, alongside the bundle.
    pub fn discover_application_uninstall_candidates(
        &self,
        request: DiscoverApplicationUninstallCandidatesRequestDto,
    ) -> Result<DiscoverApplicationUninstallCandidatesResponseDto, ApplicationError> {
        let bundle_location: Location = request.location.into();
        let bundle_path = bundle_location.to_native_path().map_err(|error| {
            ApplicationError::InvalidRequest(format!("invalid `location`: {error}"))
        })?;
        let plan = self
            .platform
            .plan_application_uninstall(&bundle_path)
            .map_err(|error| match error {
                fm_platform::PlatformError::NotFound { .. } => ApplicationError::NotFound,
                other => map_platform_error(&ActionId::new("core.uninstallApplication"), other),
            })?;
        let related_files = plan
            .related_files
            .into_iter()
            .map(uninstall_candidate_dto)
            .collect::<Result<Vec<_>, ApplicationError>>()?;
        Ok(DiscoverApplicationUninstallCandidatesResponseDto {
            bundle_identifier: plan.bundle_identifier,
            product_name: plan.product_name,
            related_files,
        })
    }

    /// Removes `request.location`'s pinned Dock icon, if it has one (task 0148 follow-up), so
    /// confirming an uninstall doesn't leave a Dock icon pointing at a now-trashed bundle. Called
    /// once the user confirms the uninstall checklist, alongside (not instead of) the Trash
    /// operation. An adapter that doesn't implement this (`PlatformError::Unsupported`) reports
    /// `removed: false` rather than an error - this is best-effort cleanup, not a required step.
    pub fn remove_application_dock_icon(
        &self,
        request: RemoveApplicationDockIconRequestDto,
    ) -> Result<RemoveApplicationDockIconResponseDto, ApplicationError> {
        let bundle_location: Location = request.location.into();
        let bundle_path = bundle_location.to_native_path().map_err(|error| {
            ApplicationError::InvalidRequest(format!("invalid `location`: {error}"))
        })?;
        let removed = match self.platform.remove_application_dock_icon(&bundle_path) {
            Ok(removed) => removed,
            Err(fm_platform::PlatformError::Unsupported { .. }) => false,
            Err(other) => {
                return Err(map_platform_error(
                    &ActionId::new("core.uninstallApplication"),
                    other,
                ));
            }
        };
        Ok(RemoveApplicationDockIconResponseDto { removed })
    }

    /// Fetches a file's git commit history for the Alt+Space metadata panel's history section
    /// (task 0135). Never errors: an empty commit list means the file has no history to show
    /// (non-local provider, outside a git working tree, or not yet committed).
    pub async fn git_file_history(
        &self,
        request: GetFileGitHistoryRequestDto,
    ) -> GetFileGitHistoryResponseDto {
        let location: Location = request.location.into();
        let commits = self
            .directories
            .git_history(&location)
            .await
            .into_iter()
            .map(Into::into)
            .collect();
        GetFileGitHistoryResponseDto { commits }
    }

    /// The tags the given entries carry (task 0330).
    ///
    /// # Errors
    /// More entries than one call accepts.
    pub fn file_tags(
        &self,
        request: fm_transport_dto::GetFileTagsRequestDto,
    ) -> Result<fm_transport_dto::GetFileTagsResponseDto, ApplicationError> {
        self.file_tags.get_tags(request)
    }

    /// Adds or removes one tag on entries (task 0330).
    ///
    /// # Errors
    /// Too many entries, an unknown tag, or the tag store could not be saved.
    pub fn assign_file_tag(
        &self,
        request: fm_transport_dto::AssignFileTagRequestDto,
    ) -> Result<(), ApplicationError> {
        self.file_tags.assign_tag(request)
    }

    /// Every tag with its entry count (task 0330).
    #[must_use]
    pub fn list_file_tags(&self) -> fm_transport_dto::ListFileTagsResponseDto {
        self.file_tags.list_tags()
    }

    /// Creates a tag (task 0330).
    ///
    /// # Errors
    /// A blank or duplicate name, too many tags, or the tag store could not be saved.
    pub fn create_file_tag(
        &self,
        request: fm_transport_dto::CreateFileTagRequestDto,
    ) -> Result<fm_transport_dto::FileTagDto, ApplicationError> {
        self.file_tags.create_tag(request)
    }

    /// Renames and/or recolours a tag (task 0330).
    ///
    /// # Errors
    /// An unknown tag, a blank or duplicate name, or the tag store could not be saved.
    pub fn update_file_tag(
        &self,
        request: fm_transport_dto::UpdateFileTagRequestDto,
    ) -> Result<(), ApplicationError> {
        self.file_tags.update_tag(request)
    }

    /// Deletes a tag and takes it off every entry (task 0330).
    ///
    /// # Errors
    /// An unknown tag, or the tag store could not be saved.
    pub fn delete_file_tag(&self, id: &str) -> Result<(), ApplicationError> {
        self.file_tags.delete_tag(id)
    }

    /// The git state of the working tree that owns a folder, for the status bar (task 0331).
    /// Never errors: no repository (or a remote provider) is an absent `repository`.
    pub async fn git_repository(
        &self,
        request: fm_transport_dto::GetGitRepositoryRequestDto,
    ) -> fm_transport_dto::GetGitRepositoryResponseDto {
        crate::files::git_repository::repository(request.location.into()).await
    }

    /// Checks out a local branch; refused, with the conflicting paths, when local changes
    /// would be overwritten (task 0331).
    ///
    /// # Errors
    /// An unknown branch, or a folder that is not in a git working tree.
    pub async fn switch_git_branch(
        &self,
        request: fm_transport_dto::SwitchGitBranchRequestDto,
    ) -> Result<fm_transport_dto::SwitchGitBranchResponseDto, ApplicationError> {
        crate::files::git_repository::switch_branch(request.location.into(), request.branch).await
    }
}
