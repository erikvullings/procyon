import type {
  ArchiveCredentialRequest,
  ArchiveEdit,
  ArchiveSummaryRequest,
  ArchiveSummaryResult,
  AssignFileTagRequest,
  AttributeChangePreview,
  AttributeScope,
  BeginOneDriveAuthorizationResponse,
  CalculateFolderSizeRequest,
  CalculateFolderSizeResult,
  CompareDiskUsageScanRequest,
  Connection,
  ConnectionId,
  CreateConnectionRequest,
  CreateFaviconRequest,
  CreateFaviconResult,
  CreateFileTagRequest,
  CreateShareLinkRequest,
  CreateWorkspaceRequest,
  DeleteFileTagRequest,
  DeleteSavedDiskUsageScanRequest,
  DirectorySnapshot,
  DiscoverApplicationUninstallCandidatesRequest,
  DiscoverApplicationUninstallCandidatesResult,
  DiskUsageComparison,
  DocxPreview,
  DocxPreviewResource,
  DocxPreviewSessionRequest,
  EditableFile,
  EditableFileSave,
  EntryMetadata,
  EntryMetadataRequest,
  EntrySummary,
  FileRangeChunk,
  FileTag,
  FileTagsRequest,
  FileTagsResult,
  FinderTags,
  GeoConversionReport,
  GeocodeResponse,
  GeoDocument,
  GeoMessage,
  GeoMinify,
  GeoMinifyPreview,
  GeoReadOptions,
  GeoTargetFormat,
  GitDiscardRequest,
  GitFileDiffRequest,
  GitFileDiffResult,
  GitFileHistoryRequest,
  GitFileHistoryResult,
  GitRepositoryRequest,
  GitRepositoryResult,
  GitStagedRequest,
  GitStagedResult,
  GitStageRequest,
  HostKeyProbe,
  ImageGpsEntry,
  ImageMetadata,
  ImageSummary,
  InspectAttributesResult,
  InspectSplitSetResult,
  ListDirectoryRequest,
  ListFileTagsResult,
  ListSavedDiskUsageScansRequest,
  ListSavedDiskUsageScansResult,
  LoadEditableFileRequest,
  Location,
  NavigateRequest,
  OneDriveAuthorizationAttempt,
  OneDriveDriveOptions,
  OpenDocxPreviewRequest,
  OpenPptxPreviewRequest,
  OpenSqliteViewRequest,
  OpenStructuredViewRequest,
  PhotoCulling,
  PptxPreview,
  PptxPreviewSessionRequest,
  PreviousVersionsRequest,
  PreviousVersionsResult,
  PreviousVersionTarget,
  QuerySqliteViewRequest,
  ReadDocxPreviewResourceRequest,
  ReadFileRangeRequest,
  ReadPptxPreviewPdfRequest,
  ReadStructuredJsonWindowRequest,
  ReadStructuredRowsRequest,
  RememberedArchivePasswordRequest,
  RemoveApplicationDockIconRequest,
  RemoveApplicationDockIconResult,
  ResolveArchiveEditRequest,
  ResolveMetadataTokensRequest,
  ResolveMetadataTokensResult,
  SaveDiskUsageScanRequest,
  SavedDiskUsageScan,
  SavedVersionCopy,
  SaveEditableFileRequest,
  ScanDiskUsageRequest,
  SearchInFileRequest,
  SearchInFileResult,
  SearchStructuredRowsRequest,
  SetDirectoryWatchesRequest,
  SetPaneActivityRequest,
  ShareLink,
  SpotlightComment,
  SqliteQueryResult,
  SqliteView,
  SqliteViewSessionRequest,
  SshConfigImportResult,
  SshConfigPreview,
  StructuredJsonWindow,
  StructuredRowSearch,
  StructuredRows,
  StructuredView,
  StructuredViewSessionRequest,
  StructuredViewStatus,
  SwitchGitBranchRequest,
  SwitchGitBranchResult,
  UpdateConnectionRequest,
  UpdateFileTagRequest,
  UpdateStructuredViewRequest,
  ValidateRenameBatchRequest,
  ValidateRenameBatchResult,
  WorkspaceCommand,
  WorkspaceId,
  WorkspaceProjection,
  WorkspaceSummary,
} from '../../models';
import type { Operation } from '../../models/operation';
import type { ReadVideoSubtitleRequest, VideoDescription, VideoSegment } from '../../models/video';
import type { HydrationOutcomeDto } from '../generated/models/hydrationOutcomeDto';
import type { UploadFileOptions } from './browser-transfer';

/** The size and format of {@link WorkspaceClient.getImageRendition}. */
export interface ImageRenditionOptions {
  readonly format: 'jpeg' | 'png' | 'webp';
  readonly maxPx?: number;
}

/**
 * Workspace lifecycle, navigation, previews, metadata and connected locations.
 */
export interface WorkspaceClient {
  /**
   * Accepts (persists) a host-key fingerprint for an SSH connection (task
   * 0104, spec §6.4). Never call this with a fingerprint the caller has not
   * shown the user for confirmation - the backend re-probes the host before
   * persisting, but this is the only path that ever writes to the
   * known-hosts store.
   */
  acceptSshHostKey(
    connectionId: ConnectionId,
    fingerprint: string,
    signal?: AbortSignal,
  ): Promise<void>;

  /** Lists the hosts of the backend machine's `~/.ssh/config` and what importing each would do. */
  previewSshConfigImport(signal?: AbortSignal): Promise<SshConfigPreview>;

  /** Creates or updates a saved connection for each of `aliases` from `~/.ssh/config`. */
  importSshConfig(aliases: readonly string[], signal?: AbortSignal): Promise<SshConfigImportResult>;

  /**
   * Answers a round of SSH login questions announced by a `connection.sshPrompt` event, one answer
   * per question in order, or cancels the login with `null` (keyboard-interactive, task 0505).
   */
  answerSshPrompt(
    promptId: string,
    answers: readonly string[] | null,
    signal?: AbortSignal,
  ): Promise<void>;

  /** Computes an archive's format, entry counts, and compressed/uncompressed sizes (task 0141). */
  archiveSummary(
    request: ArchiveSummaryRequest,
    signal?: AbortSignal,
  ): Promise<ArchiveSummaryResult>;

  /** Problems that would stop a batch rename, found before it runs (task 0524). */
  validateRenameBatch(
    request: ValidateRenameBatchRequest,
    signal?: AbortSignal,
  ): Promise<ValidateRenameBatchResult>;

  /** Earlier copies of a file or folder kept in storage snapshots (task 0534). */
  previousVersions(
    request: PreviousVersionsRequest,
    signal?: AbortSignal,
  ): Promise<PreviousVersionsResult>;

  /** Creates a link that others can open a file or folder on a storage service through. */
  createShareLink(request: CreateShareLinkRequest, signal?: AbortSignal): Promise<ShareLink>;

  /** Makes a cloud version of a file its content again (task 0507). */
  restorePreviousVersion(target: PreviousVersionTarget, signal?: AbortSignal): Promise<void>;

  /** Saves a cloud version of a file as a new file beside it (task 0507). */
  /** Downloads a service's version of a file, as a read-only local file to view or compare. */
  openPreviousVersion(target: PreviousVersionTarget, signal?: AbortSignal): Promise<EntrySummary>;
  savePreviousVersionCopy(
    target: PreviousVersionTarget,
    signal?: AbortSignal,
  ): Promise<SavedVersionCopy>;

  /**
   * Starts OneDrive authorization and opens the returned Microsoft URL in the
   * host's system browser. OAuth codes and tokens remain backend-owned.
   */
  beginOneDriveAuthorization(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<BeginOneDriveAuthorizationResponse>;

  /** The drives a signed-in OneDrive connection can be rooted at (task 0507). */
  listOneDriveDrives(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<OneDriveDriveOptions>;

  cacheArchivePassword(request: ArchiveCredentialRequest, signal?: AbortSignal): Promise<void>;

  /** Uses the password remembered for an archive; `true` when one was applied (task 0498). */
  useRememberedArchivePassword(
    request: RememberedArchivePasswordRequest,
    signal?: AbortSignal,
  ): Promise<boolean>;

  /** Nested archives whose edits are waiting to be written back into their container. */
  listArchiveEdits(signal?: AbortSignal): Promise<ArchiveEdit[]>;

  /** Writes a nested archive's pending edits back into its container, or discards them. */
  resolveArchiveEdit(request: ResolveArchiveEditRequest, signal?: AbortSignal): Promise<void>;

  /** Recursively sums a directory's total size (task 0071's Total Commander-style folder-size
   * key). Aborting `signal` (e.g. because the cursor moved to a different entry) stops the walk
   * being applied - the same one-shot cancellation convention as `readFileRange`/`searchInFile`. */
  calculateFolderSize(
    request: CalculateFolderSizeRequest,
    signal?: AbortSignal,
  ): Promise<CalculateFolderSizeResult>;

  /** Cancels an active disk-usage scan. */
  cancelDiskUsage(scanId: string, signal?: AbortSignal): Promise<void>;

  cancelOneDriveAuthorization(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt>;

  closeDocxPreview(request: DocxPreviewSessionRequest, signal?: AbortSignal): Promise<void>;

  closePptxPreview(request: PptxPreviewSessionRequest, signal?: AbortSignal): Promise<void>;

  closeSqliteView(request: SqliteViewSessionRequest, signal?: AbortSignal): Promise<void>;

  closeStructuredView(request: StructuredViewSessionRequest, signal?: AbortSignal): Promise<void>;

  /**
   * Attempts to connect. See the backend `fm_connections::ConnectionService`
   * for the honest scope of this operation before task 0104/0106 register a
   * real protocol dialer.
   */
  connectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection>;

  /** Converts GeoJSON text (an editor's content) into a text format (task 0281). */
  convertGeoText(
    text: string,
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<{ content: string; extension: string; notes: GeoMessage[] }>;

  createConnection(request: CreateConnectionRequest, signal?: AbortSignal): Promise<Connection>;

  createWorkspace(
    request: CreateWorkspaceRequest,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection>;

  deleteConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<void>;

  deleteWorkspace(
    workspaceId: WorkspaceId,
    expectedRevision?: number,
    signal?: AbortSignal,
  ): Promise<void>;

  disconnectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection>;

  /** Scans a `.app` bundle's well-known related-file locations, for the uninstall review
   * checklist (task 0148). Read-only: nothing is deleted by this call, and nothing outside the
   * fixed set of well-known macOS locations is ever touched. */
  discoverApplicationUninstallCandidates(
    request: DiscoverApplicationUninstallCandidatesRequest,
    signal?: AbortSignal,
  ): Promise<DiscoverApplicationUninstallCandidatesResult>;

  dispatchWorkspaceCommand(
    command: WorkspaceCommand,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection>;

  getConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection>;

  getEntryMetadata(request: EntryMetadataRequest, signal?: AbortSignal): Promise<EntryMetadata>;

  /** Lazily fetches a native PNG icon; unsupported/failure is a themed-icon fallback. */
  getFileIcon(sampleLocationUri: string, signal?: AbortSignal): Promise<Uint8Array | undefined>;

  /** Lazily fetches an entry's Finder tags; unsupported/failure is an empty-tags fallback
   * (task 0136), mirroring {@link getThumbnail}'s per-entry lazy/cache/fallback contract. */
  getFinderTags(locationUri: string, signal?: AbortSignal): Promise<FinderTags | undefined>;

  getOneDriveAuthorizationAttempt(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt>;

  /** Reads an entry's Spotlight comment (Get Info's "Comments:" field); unsupported/failure is
   * an absent-comment fallback (task 0136). */
  getSpotlightComment(
    locationUri: string,
    signal?: AbortSignal,
  ): Promise<SpotlightComment | undefined>;

  getStructuredViewStatus(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<StructuredViewStatus>;

  /**
   * Downloads an online-only file by reading it so the OS materialises it (task 0164, phase 2).
   * Rejects for folders and when the file is outside the accessible roots.
   */
  downloadEntry(location: Location, signal?: AbortSignal): Promise<HydrationOutcomeDto>;

  /** Frees the local copy of an iCloud Drive file, keeping it in iCloud (task 0164, phase 3). */
  freeLocalSpace(location: Location, signal?: AbortSignal): Promise<void>;

  /** Keeps a OneDrive file on this device, downloading it if needed (task 0164, phase 4). */
  keepDownloaded(location: Location, signal?: AbortSignal): Promise<void>;

  /** Lazily fetches a downscaled JPEG preview; unsupported/failure is an icon fallback (task 0134). */
  getThumbnail(
    locationUri: string,
    size: 'small' | 'medium' | 'large',
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined>;

  /** A JPEG, PNG or WebP copy of a picture the web view cannot decode (task 0502), turned
   * upright and in sRGB; full size without `maxPx`. Rejects when it cannot be drawn. */
  getImageRendition(
    location: Location,
    options: ImageRenditionOptions,
    signal?: AbortSignal,
  ): Promise<Uint8Array>;

  /** Deletes every cached thumbnail (task 0500); tiles are made again when scrolled into view. */
  clearThumbnailCache(signal?: AbortSignal): Promise<void>;

  getWorkspace(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection>;

  /** Fetches a file's git commit history, for the Alt+Space metadata panel's history section
   * (task 0135). Resolves to an empty commit list (never rejects) when the file has no history
   * to show: outside a git working tree, on a non-local provider, or not yet committed. */
  gitFileHistory(
    request: GitFileHistoryRequest,
    signal?: AbortSignal,
  ): Promise<GitFileHistoryResult>;

  /** The git state of the working tree that owns a folder or file, for the status bar (task
   * 0331). Resolves to no `repository` (never rejects) outside a git working tree or on a
   * non-local provider. Pull and push are the `gitPull`/`gitPush` operations. */
  gitRepository(request: GitRepositoryRequest, signal?: AbortSignal): Promise<GitRepositoryResult>;

  /** The tags the given entries carry (task 0330); untagged entries are omitted. */
  fileTags(request: FileTagsRequest, signal?: AbortSignal): Promise<FileTagsResult>;

  /** Adds or removes one tag on entries. */
  assignFileTag(request: AssignFileTagRequest, signal?: AbortSignal): Promise<void>;

  /** Every tag with its entry count, in creation order. */
  listFileTags(signal?: AbortSignal): Promise<ListFileTagsResult>;

  /** Creates a tag: a name (unique ignoring case) and a palette colour (task 0330). */
  createFileTag(request: CreateFileTagRequest, signal?: AbortSignal): Promise<FileTag>;

  /** Renames and/or recolours a tag. */
  updateFileTag(request: UpdateFileTagRequest, signal?: AbortSignal): Promise<void>;

  /** Deletes a tag and takes it off every entry. */
  deleteFileTag(request: DeleteFileTagRequest, signal?: AbortSignal): Promise<void>;

  /** Where to read the two sides of a git comparison of a file (task 0526). */
  gitFileDiff(request: GitFileDiffRequest, signal?: AbortSignal): Promise<GitFileDiffResult>;

  /** Stages or unstages entries of one working tree. */
  gitStage(request: GitStageRequest, signal?: AbortSignal): Promise<void>;

  /** Restores a file from `HEAD`, keeping its content in the trash. Rejects, changing nothing,
   * when there is nothing to discard or no usable trash. */
  gitDiscard(request: GitDiscardRequest, signal?: AbortSignal): Promise<void>;

  /** What the next commit would contain. Committing is the `gitCommit` operation. */
  gitStaged(request: GitStagedRequest, signal?: AbortSignal): Promise<GitStagedResult>;

  /** Checks out a local branch. A switch that would overwrite local changes is refused with
   * `switched: false` and the conflicting paths; other failures reject (task 0331). */
  switchGitBranch(
    request: SwitchGitBranchRequest,
    signal?: AbortSignal,
  ): Promise<SwitchGitBranchResult>;

  /**
   * Reads which permission, ownership and attribute edits the selection supports (per provider and
   * platform) and each entry's current state (task 0258).
   */
  inspectAttributes(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectAttributesResult>;

  /**
   * Detects the split set (`name.001`, `name.002`, …) a selection of part files belongs to, whether
   * a manifest sits next to it, and why it cannot be joined when it cannot (task 0257).
   */
  inspectSplitSet(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectSplitSetResult>;

  /** Lists every stored connection profile with its current runtime status (task 0103). */
  listConnections(signal?: AbortSignal): Promise<Connection[]>;

  listDirectory(request: ListDirectoryRequest, signal?: AbortSignal): Promise<DirectorySnapshot>;

  /** Lists the immediate child directories of a location, for the directory-tree sidebar (task
   * 0139). Not bound to a pane, unlike {@link listDirectory}: expanding a tree node never
   * disturbs a pane's own in-flight listing for the same location. */
  listDirectoryChildren(
    location: Location,
    showHidden: boolean,
    signal?: AbortSignal,
  ): Promise<readonly EntrySummary[]>;

  listWorkspaces(signal?: AbortSignal): Promise<WorkspaceSummary[]>;

  loadEditableFile(request: LoadEditableFileRequest, signal?: AbortSignal): Promise<EditableFile>;

  /**
   * URL template (`{z}/{x}/{y}` placeholders) of the backend tile proxy for the configured raster
   * basemap. The web view loads tiles from the backend and never contacts the provider (task 0275).
   */
  mapTileUrlTemplate(): Promise<string>;

  /**
   * Returns a URL an `<audio>`/`<video>` element can load with seeking (task 0260): HTTP `Range`
   * requests against the Axum host, the `procyon-media` scheme on desktop. The backend streams
   * bounded byte ranges, so large and remote files never load into memory whole.
   */
  mediaUrl(location: Location, signal?: AbortSignal): Promise<string>;

  /** The tracks, subtitles and fragments of a video (task 0519). */
  describeVideo(location: Location, signal?: AbortSignal): Promise<VideoDescription>;

  /** One subtitle of a video as WebVTT text. */
  readVideoSubtitle(request: ReadVideoSubtitleRequest, signal?: AbortSignal): Promise<string>;

  /** One part of a video repackaged as fragmented MP4, without re-encoding the pictures. */
  readVideoSegment(
    location: Location,
    segment: VideoSegment,
    signal?: AbortSignal,
  ): Promise<ArrayBuffer>;

  /**
   * Browser host only (task 0527): a URL that makes the browser save `location` as a file.
   * Desktop hosts reject it; they drag files out natively.
   */
  downloadUrl(location: Location): Promise<string>;

  /** Browser host only (task 0527): a URL that saves the selection as one ZIP, streamed live. */
  downloadZipUrl(locations: readonly Location[]): Promise<string>;

  /**
   * Browser host only (task 0527): uploads a file from the person's computer into `directory`
   * in resumable chunks and resolves with the operation that delivers it (conflicts ask).
   */
  uploadFile(directory: Location, file: File, options?: UploadFileOptions): Promise<Operation>;

  navigatePane(request: NavigateRequest, signal?: AbortSignal): Promise<DirectorySnapshot>;

  openDocxPreview(request: OpenDocxPreviewRequest, signal?: AbortSignal): Promise<DocxPreview>;

  openPptxPreview(request: OpenPptxPreviewRequest, signal?: AbortSignal): Promise<PptxPreview>;

  /** Opens a read-only SQLite database session (task 0251): schema plus later paged queries. */
  openSqliteView(request: OpenSqliteViewRequest, signal?: AbortSignal): Promise<SqliteView>;

  openStructuredView(
    request: OpenStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView>;

  openWorkspace(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection>;

  /** Parses GeoJSON text for live validation while editing (task 0278); never throws on bad text. */
  parseGeoText(text: string, signal?: AbortSignal): Promise<GeoDocument>;

  /** Counts the entries a `changeAttributes` operation would touch before it is applied (task 0258). */
  previewAttributeChange(
    locations: readonly Location[],
    recursive: boolean,
    scope: AttributeScope,
    signal?: AbortSignal,
  ): Promise<AttributeChangePreview>;

  /** Reports what converting geographic files to `format` would lose, per file (task 0281). */
  previewGeoConversion(
    locations: readonly Location[],
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<GeoConversionReport[]>;

  /** Estimates what a minification would do to a file, without writing anything (task 0282). */
  previewGeoMinify(
    location: Location,
    minify: GeoMinify,
    signal?: AbortSignal,
  ): Promise<GeoMinifyPreview>;

  /**
   * Probes an SSH connection's currently presented host key without
   * authenticating (task 0104, spec §6.4) - lets a caller decide whether to
   * accept a never-seen or changed key before `connect`/`test` report
   * `hostKeyUnverified`/`hostKeyMismatch` via the connection's `status`.
   */
  probeSshHostKey(connectionId: ConnectionId, signal?: AbortSignal): Promise<HostKeyProbe>;

  /** Reads one page of a table/view (with search, filters, sort) or of a read-only SQL result. */
  querySqliteView(
    request: QuerySqliteViewRequest,
    signal?: AbortSignal,
  ): Promise<SqliteQueryResult>;

  readDocxPreviewResource(
    request: ReadDocxPreviewResourceRequest,
    signal?: AbortSignal,
  ): Promise<DocxPreviewResource>;

  /** Reads one bounded byte range from a file, for the in-app large file viewer (task 0088). */
  readFileRange(request: ReadFileRangeRequest, signal?: AbortSignal): Promise<FileRangeChunk>;

  /** Reads a GeoJSON, GPX, KML or KMZ file into GeoJSON features (tasks 0277-0280). */
  readGeoFile(
    location: Location,
    signal?: AbortSignal,
    options?: GeoReadOptions,
  ): Promise<GeoDocument>;

  /**
   * Searches places with the configured geocoder (task 0532). Call only for text the person
   * typed: the query leaves the computer.
   */
  geocodePlaces(query: string, signal?: AbortSignal): Promise<GeocodeResponse>;

  /**
   * Reads GPS position and capture time of up to 100 images from their leading bytes only
   * (task 0276); an unreadable image is flagged instead of failing the batch.
   */
  readImageGps(locations: readonly Location[], signal?: AbortSignal): Promise<ImageGpsEntry[]>;

  /**
   * Reads a display summary (size, depth, camera, exposure, rating) of up to 64 images from their
   * leading bytes only (task 0347); an unreadable image is flagged instead of failing the batch.
   */
  readImageSummaries(locations: readonly Location[], signal?: AbortSignal): Promise<ImageSummary[]>;
  /** Ratings, pick flags and colour labels of at most 200 photos (task 0518). */
  readPhotoCulling(locations: readonly Location[], signal?: AbortSignal): Promise<PhotoCulling[]>;

  /**
   * Reads every EXIF, GPS, IPTC, XMP and ICC tag of an image from its leading bytes (task 0273).
   * Works for local, archive and remote entries because the backend reads through the VFS.
   */
  readImageMetadata(location: Location, signal?: AbortSignal): Promise<ImageMetadata>;

  readPptxPreviewPdf(
    request: ReadPptxPreviewPdfRequest,
    signal?: AbortSignal,
  ): Promise<FileRangeChunk>;

  readStructuredJsonWindow(
    request: ReadStructuredJsonWindowRequest,
    signal?: AbortSignal,
  ): Promise<StructuredJsonWindow>;

  readStructuredRows(
    request: ReadStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRows>;

  /** Removes a `.app` bundle's pinned Dock icon, if it has one, once the user confirms an
   * uninstall (task 0148 follow-up) - otherwise the icon is left dangling, pointing at a
   * now-trashed bundle. `removed: false` is a normal outcome (there was none to remove), not a
   * failure. */
  removeApplicationDockIcon(
    request: RemoveApplicationDockIconRequest,
    signal?: AbortSignal,
  ): Promise<RemoveApplicationDockIconResult>;

  renameWorkspace(
    workspaceId: WorkspaceId,
    name: string,
    expectedRevision: number,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection>;

  /** The value of an expression with units; rejects with what is wrong with it. */
  calculate(expression: string, signal?: AbortSignal): Promise<string>;

  /** Draws a website icon set into a `favicon` folder; refuses an existing one unless told. */
  createFavicon(request: CreateFaviconRequest, signal?: AbortSignal): Promise<CreateFaviconResult>;

  /** Creates a file holding `dataBase64` (at most 20 MiB); refuses to replace one. */
  createFileWithContent(
    location: Location,
    dataBase64: string,
    signal?: AbortSignal,
  ): Promise<void>;
  /**
   * Resolves audio-tag and EXIF tokens for multi-rename patterns (task 0267). The backend
   * resolves and sanitises the values so both hosts produce identical names.
   */
  resolveMetadataTokens(
    request: ResolveMetadataTokensRequest,
    signal?: AbortSignal,
  ): Promise<ResolveMetadataTokensResult>;

  saveEditableFile(
    request: SaveEditableFileRequest,
    signal?: AbortSignal,
  ): Promise<EditableFileSave>;

  /** Builds a bounded hierarchical disk-usage tree for a local directory (task 0118). */
  /** Starts an event-driven disk-usage scan. Progress, completion, and failure arrive through the
   * backend event stream, so this promise only covers request acceptance. */
  scanDiskUsage(request: ScanDiskUsageRequest, signal?: AbortSignal): Promise<void>;

  /** Keeps a finished disk-usage scan (task 0516). */
  saveDiskUsageScan(
    request: SaveDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<SavedDiskUsageScan>;

  /** Lists the scans saved for a folder, newest first. */
  listSavedDiskUsageScans(
    request: ListSavedDiskUsageScansRequest,
    signal?: AbortSignal,
  ): Promise<ListSavedDiskUsageScansResult>;

  /** Removes one saved scan. */
  deleteSavedDiskUsageScan(
    request: DeleteSavedDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<void>;

  /** Compares a finished scan with a saved one. */
  compareDiskUsageScan(
    request: CompareDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<DiskUsageComparison>;

  /** Searches a single file's content, for the in-app large file viewer (task 0088). */
  searchInFile(request: SearchInFileRequest, signal?: AbortSignal): Promise<SearchInFileResult>;

  searchStructuredRows(
    request: SearchStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRowSearch>;

  /** Replaces an entry's complete set of Finder tags, matching Finder's own all-at-once tag
   * editor semantics (task 0136). Throws on failure - unlike the lazy read above, a write is a
   * deliberate user action and must surface its own error rather than fail silently. */
  setFinderTags(locationUri: string, tags: FinderTags, signal?: AbortSignal): Promise<FinderTags>;

  /** Replaces the folders a directory tree watches (task 0517). */
  setDirectoryWatches(request: SetDirectoryWatchesRequest, signal?: AbortSignal): Promise<void>;

  /** Marks a pane's foreground/background state (task 0109). */
  setPaneActivity(request: SetPaneActivityRequest, signal?: AbortSignal): Promise<void>;

  /** Sets or clears an entry's Spotlight comment (task 0136). Throws on failure, like
   * {@link setFinderTags}. */
  setSpotlightComment(
    locationUri: string,
    comment: SpotlightComment,
    signal?: AbortSignal,
  ): Promise<SpotlightComment>;

  /** Runs the workspace startup lifecycle (spec §5.3.7): opens `workspaceId` if given, otherwise
   * the last-active workspace, otherwise creates a default. */
  startWorkspace(workspaceId?: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection>;

  testConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection>;

  updateConnection(
    connectionId: ConnectionId,
    request: UpdateConnectionRequest,
    signal?: AbortSignal,
  ): Promise<Connection>;

  updateStructuredView(
    request: UpdateStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView>;
}
