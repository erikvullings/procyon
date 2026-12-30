import type { ApplicationUninstallCandidateDto } from '../api/generated/models/applicationUninstallCandidateDto';
import type { ArchiveSummaryResponseDto } from '../api/generated/models/archiveSummaryResponseDto';
import type { CalculateFolderSizeResponseDto } from '../api/generated/models/calculateFolderSizeResponseDto';
import type { ComparisonPageDto } from '../api/generated/models/comparisonPageDto';
import type { CreateShareLinkRequestDto } from '../api/generated/models/createShareLinkRequestDto';
import type { DiagnosticsDto } from '../api/generated/models/diagnosticsDto';
import type { DiscoverApplicationUninstallCandidatesResponseDto } from '../api/generated/models/discoverApplicationUninstallCandidatesResponseDto';
import type { DocxPreviewSessionRequestDto } from '../api/generated/models/docxPreviewSessionRequestDto';
import type { EditorConfigDto } from '../api/generated/models/editorConfigDto';
import type { GetFileGitHistoryResponseDto } from '../api/generated/models/getFileGitHistoryResponseDto';
import type { GetGitRepositoryResponseDto } from '../api/generated/models/getGitRepositoryResponseDto';
import type { GitCommitDto } from '../api/generated/models/gitCommitDto';
import type { GitFileDiffRequestDto } from '../api/generated/models/gitFileDiffRequestDto';
import type { GitFileDiffResponseDto } from '../api/generated/models/gitFileDiffResponseDto';
import type { GitLogEntryDto } from '../api/generated/models/gitLogEntryDto';
import type { GitRepositoryDto } from '../api/generated/models/gitRepositoryDto';
import type { GitStagedResponseDto } from '../api/generated/models/gitStagedResponseDto';
import type { JsonTokenSpanDto } from '../api/generated/models/jsonTokenSpanDto';
import type { LoadEditableFileResponseDto } from '../api/generated/models/loadEditableFileResponseDto';
import type { OpenDocxPreviewRequestDto } from '../api/generated/models/openDocxPreviewRequestDto';
import type { OpenDocxPreviewResponseDto } from '../api/generated/models/openDocxPreviewResponseDto';
import type { OpenPptxPreviewRequestDto } from '../api/generated/models/openPptxPreviewRequestDto';
import type { OpenPptxPreviewResponseDto } from '../api/generated/models/openPptxPreviewResponseDto';
import type { OpenSqliteViewRequestDto } from '../api/generated/models/openSqliteViewRequestDto';
import type { OpenSqliteViewResponseDto } from '../api/generated/models/openSqliteViewResponseDto';
import type { OpenStructuredViewRequestDto } from '../api/generated/models/openStructuredViewRequestDto';
import type { OpenStructuredViewResponseDto } from '../api/generated/models/openStructuredViewResponseDto';
import type { PptxPreviewSessionRequestDto } from '../api/generated/models/pptxPreviewSessionRequestDto';
import type { PreviousVersionsResponseDto } from '../api/generated/models/previousVersionsResponseDto';
import type { PreviousVersionTargetDto } from '../api/generated/models/previousVersionTargetDto';
import type { QuerySqliteViewRequestDto } from '../api/generated/models/querySqliteViewRequestDto';
import type { QuerySqliteViewResponseDto } from '../api/generated/models/querySqliteViewResponseDto';
import type { ReadDocxPreviewResourceRequestDto } from '../api/generated/models/readDocxPreviewResourceRequestDto';
import type { ReadDocxPreviewResourceResponseDto } from '../api/generated/models/readDocxPreviewResourceResponseDto';
import type { ReadFileRangeResponseDto } from '../api/generated/models/readFileRangeResponseDto';
import type { ReadPptxPreviewPdfRequestDto } from '../api/generated/models/readPptxPreviewPdfRequestDto';
import type { ReadStructuredJsonWindowRequestDto } from '../api/generated/models/readStructuredJsonWindowRequestDto';
import type { ReadStructuredJsonWindowResponseDto } from '../api/generated/models/readStructuredJsonWindowResponseDto';
import type { ReadStructuredRowsRequestDto } from '../api/generated/models/readStructuredRowsRequestDto';
import type { ReadStructuredRowsResponseDto } from '../api/generated/models/readStructuredRowsResponseDto';
import type { RemoveApplicationDockIconResponseDto } from '../api/generated/models/removeApplicationDockIconResponseDto';
import type { SavedVersionCopyDto } from '../api/generated/models/savedVersionCopyDto';
import type { SaveEditableFileResponseDto } from '../api/generated/models/saveEditableFileResponseDto';
import type { SearchInFileMatchDto } from '../api/generated/models/searchInFileMatchDto';
import type { SearchInFileResponseDto } from '../api/generated/models/searchInFileResponseDto';
import type { SearchStructuredRowsRequestDto } from '../api/generated/models/searchStructuredRowsRequestDto';
import type { SearchStructuredRowsResponseDto } from '../api/generated/models/searchStructuredRowsResponseDto';
import type { SemanticSearchCoverageDto } from '../api/generated/models/semanticSearchCoverageDto';
import type { SemanticSearchResultDto } from '../api/generated/models/semanticSearchResultDto';
import type { ShareLinkDto } from '../api/generated/models/shareLinkDto';
import type { SortDescriptorDto } from '../api/generated/models/sortDescriptorDto';
import type { SqliteCellDto } from '../api/generated/models/sqliteCellDto';
import type { SqliteColumnFilterDto } from '../api/generated/models/sqliteColumnFilterDto';
import type { SqliteFilterOperatorDto } from '../api/generated/models/sqliteFilterOperatorDto';
import type { SqliteObjectDto } from '../api/generated/models/sqliteObjectDto';
import type { SqliteQuerySourceDto } from '../api/generated/models/sqliteQuerySourceDto';
import type { SqliteViewSessionRequestDto } from '../api/generated/models/sqliteViewSessionRequestDto';
import type { StructuredRowDto } from '../api/generated/models/structuredRowDto';
import type { StructuredViewSessionRequestDto } from '../api/generated/models/structuredViewSessionRequestDto';
import type { StructuredViewStatusDto } from '../api/generated/models/structuredViewStatusDto';
import type { SwitchGitBranchResponseDto } from '../api/generated/models/switchGitBranchResponseDto';
import type { SyncPlanDto } from '../api/generated/models/syncPlanDto';
import type { UpdateStructuredViewRequestDto } from '../api/generated/models/updateStructuredViewRequestDto';
import type { ValidateRenameBatchResponseDto } from '../api/generated/models/validateRenameBatchResponseDto';
import type { ActionInvocationContext } from './action';
import type { ChangeAttributes } from './attributes';
import type { AudioTagEdit } from './audio-tags';
import type { ChecksumAlgorithm } from './checksum';
import type { ComicCompression } from './comic-compression';
import {
  type ComparisonCriteria,
  type ComparisonEntry,
  comparisonEntryFromDto,
  type SyncMode,
  type SyncPlanItem,
  syncPlanItemFromDto,
} from './comparison';
import type { GeoTransform } from './geo';
import type { ActionId, EntryId, OperationId, PaneId, WorkspaceId } from './ids';
import type { ImageMetadataEdit } from './image-metadata';
import type { ImageTransform } from './image-transform';
import type { Location } from './location';
import type { ConflictPolicy, LinkRequest, OperationKind } from './operation';
import type { PdfEdit } from './pdf-edit';
import type { PhotoCullingChange } from './photo-culling';
import type { SearchExecutionMode, SearchProviderLimitation, SearchQuery } from './search';
import type { SplitFile } from './split';

/** Open column sort descriptor shared by workspace views and directory requests. */
export type SortDescriptor = SortDescriptorDto;

/**
 * Requests the entries of a directory (`POST /api/v1/directories/list`),
 * mirroring `fm_transport_dto::ListDirectoryRequest`.
 */
export interface ListDirectoryRequest {
  workspaceId: string;
  paneId: PaneId;
  requestId: string;
  location: Location;
  continuationToken?: string;
  sort?: SortDescriptor[];
  showHidden?: boolean;
  foldersFirst?: boolean;
  showGitStatus?: boolean;
}

/**
 * Requests navigation to a new location (`POST /api/v1/navigation/open`),
 * mirroring `fm_transport_dto::NavigateRequest`.
 */
export interface NavigateRequest {
  workspaceId: string;
  paneId: PaneId;
  requestId: string;
  location: Location;
  sort?: SortDescriptor[];
  showHidden?: boolean;
  foldersFirst?: boolean;
  showGitStatus?: boolean;
}

/**
 * Requests detailed metadata for a single entry
 * (`POST /api/v1/entries/metadata`), mirroring
 * `fm_transport_dto::EntryMetadataRequest`.
 */
export interface EntryMetadataRequest {
  entryId: EntryId;
  location: Location;
  verifyIdentity?: boolean;
  expectedSize?: number;
  expectedModifiedAt?: string;
}

/**
 * Marks whether a pane is currently in the foreground, so a poll-tracked
 * directory watch (SFTP, FTP, ...) can poll less often while backgrounded
 * (`POST /api/v1/directories/activity`, task 0109), mirroring
 * `fm_transport_dto::SetPaneActivityRequest`.
 */
export interface SetPaneActivityRequest {
  paneId: PaneId;
  active: boolean;
}

/** Replaces the folders whose changes are reported for a workspace's directory tree
 * (`POST /api/v1/directories/watches`, task 0517). Changes arrive as `directory.changed` events. */
export interface SetDirectoryWatchesRequest {
  workspaceId: WorkspaceId;
  locations: readonly Location[];
}

/** Supplies an archive password to the backend-session-only credential cache. */
export interface ArchiveCredentialRequest {
  location: Location;
  password: string;
  /** Also keep the password in the credential store, for this exact archive file. */
  remember?: boolean | undefined;
}

/** Asks the backend to use the password remembered for an archive. */
export interface RememberedArchivePasswordRequest {
  location: Location;
}

/** A nested archive with changes that are not yet written back to its containing archive. */
export interface ArchiveEdit {
  /** Root of the nested archive; pass it back unchanged to resolve the edit. */
  location: Location;
  /** File name of the nested archive, for display. */
  name: string;
}

/** Writes a nested archive's pending changes into its container (`commit`) or drops them. */
export interface ResolveArchiveEditRequest {
  location: Location;
  commit: boolean;
}

/**
 * Starts a mutating operation (spec §17). No backend DTO exists yet
 * (operations land in tasks 0037+); fields mirror the domain `Operation`
 * struct until then.
 */
export type ArchiveFormat = 'zip' | 'sevenZip' | 'tar' | 'tarGz' | 'tarXz' | 'tarZst';

/** Options of a `createArchive` or `moveToArchive` operation beyond format and level. */
export interface ArchiveCreateOptions {
  /** AES-256 password (ZIP and 7z). Sent once, never stored. */
  readonly password?: string;
  /** Also encrypt the file names (7z with a password). */
  readonly encryptNames?: boolean;
  /** Split into volumes of this many MiB. */
  readonly splitMegabytes?: number;
  /** Store files that are already compressed. */
  readonly storeCompressed?: boolean;
}

export interface StartOperationRequest {
  type: OperationKind;
  sources: readonly Location[];
  destination?: Location;
  /**
   * Per-source destinations for a batch `rename` (task 0072 multi-rename), one entry per
   * `sources` item in the same order. Omitted for every other operation kind and for a
   * single-entry rename, which keeps using `destination` instead.
   */
  destinations?: readonly Location[];
  conflictPolicy: ConflictPolicy;
  name?: string;
  archiveFormat?: ArchiveFormat;
  archiveCompressionLevel?: number | undefined;
  /** Password, name encryption, volume size and store options (task 0498). */
  archiveOptions?: ArchiveCreateOptions | undefined;
  createIntermediateDirectories?: boolean;
  /** UTF-8 text written into the file by a `createFile` operation (task 0264). */
  initialContent?: string;
  /** An `http(s)` address a `createFile` operation downloads into the file (task 0528). */
  sourceUrl?: string;
  /** Proceed although the destination looks too small; recorded as a warning (task 0272). */
  skipSpaceCheck?: boolean;
  /** The metadata changes of an `editImageMetadata` operation (task 0274). */
  imageMetadataEdit?: ImageMetadataEdit;
  /** The options of a `compressComics` operation (task 0562). */
  comicCompression?: ComicCompression;
  /** The change of a `cullPhotos` operation (task 0518). */
  photoCulling?: PhotoCullingChange;
  /** The change of a `changeAttributes` operation (task 0258). */
  attributeChange?: ChangeAttributes;
  /** The options of a `splitFile` operation (task 0257). */
  splitFile?: SplitFile;
  /** The changes of a `transformImages` operation (task 0536). */
  imageTransform?: ImageTransform;
  /** The message of a `gitCommit` operation (task 0526). */
  gitCommit?: GitCommit;
  /** The changes of an `editAudioTags` operation (task 0538). */
  audioTagEdit?: AudioTagEdit;
  /** The options of an `editPdf` operation (task 0537). */
  pdfEdit?: PdfEdit;
  /** The conversion of a `transformGeo` operation (task 0281). */
  geoTransform?: GeoTransform;
  symlinkPolicy?: 'copyLink' | 'copyTarget';
  permanentDeleteConfirmed?: boolean;
  overrideReadOnly?: boolean;
  /** Link kind and target style for a `createLink` operation (task 0168). */
  link?: LinkRequest;
  /** Verify each copied file against its source before it is saved (task 0302). */
  verifyTransfer?: boolean;
  /** Give a copy across providers the source's modification time; absent means yes (task 0494). */
  keepModifiedTimes?: boolean;
  /** Also carry Windows alternate streams and explicit permissions; absent means no (task 0494). */
  keepWindowsMetadata?: boolean;
  /** A batch rename keeps the renames that succeeded when another fails (task 0524). */
  allowPartial?: boolean;
}

/** Submits the user's decision for a queued conflict (spec §17). */
export type ConflictResolution =
  | 'confirm'
  | 'skip'
  | 'overwrite'
  | 'renameNew'
  | 'renameExisting'
  | 'resume'
  | 'cancelOperation';

export interface ResolveConflictRequest {
  operationId: OperationId;
  resolution: ConflictResolution;
  applyToAllSimilar: boolean;
}

/** Invokes a registered action (spec §18). */
export interface InvokeActionRequest {
  actionId: ActionId;
  parameters?: unknown;
  context: ActionInvocationContext;
}

/**
 * Starts a recursive, cancellable search (filename and/or content,
 * `POST /api/v1/search`, task 0068/0089), mirroring `fm_transport_dto::StartSearchRequestDto`.
 */
export interface StartSearchRequest {
  query: string;
  contentQuery?: string | undefined;
  contentRegex?: boolean;
  contentCaseSensitive?: boolean;
  contentWholeWord?: boolean;
  recurse?: boolean;
  showHidden?: boolean;
  roots: readonly Location[];
  workspaceId: string;
  structuredQuery?: SearchQuery;
}

/**
 * Identifies a started search and its `search://local/{searchId}` virtual
 * result location, mirroring `fm_transport_dto::StartSearchResponseDto`.
 */
export interface StartSearchResult {
  searchId: string;
  location: Location;
  limitations: readonly SearchProviderLimitation[];
  executionMode: SearchExecutionMode;
  semanticResults?: readonly SemanticSearchResultDto[];
  semanticCoverage?: SemanticSearchCoverageDto;
}

/**
 * Requests a byte range from a single file (`POST /api/v1/files/range`,
 * task 0088), mirroring `fm_transport_dto::ReadFileRangeRequestDto`.
 */
export interface ReadFileRangeRequest {
  location: Location;
  offset: number;
  length: number;
}

/**
 * One chunk of a file's content, mirroring
 * `fm_transport_dto::ReadFileRangeResponseDto`. Field shapes match the wire
 * DTO exactly, so no separate mapper is needed.
 */
export type FileRangeChunk = ReadFileRangeResponseDto;

/** Provider-neutral bounded semantic DOCX preview session contracts (task 0171). */
export type OpenDocxPreviewRequest = OpenDocxPreviewRequestDto;
export type DocxPreview = OpenDocxPreviewResponseDto;
export type DocxPreviewResourceDescriptor = OpenDocxPreviewResponseDto['resources'][number];
export type DocxPreviewSessionRequest = DocxPreviewSessionRequestDto;
export type ReadDocxPreviewResourceRequest = ReadDocxPreviewResourceRequestDto;
export type DocxPreviewResource = ReadDocxPreviewResourceResponseDto;

/** Provider-neutral bounded rendered PowerPoint preview session contracts (task 0173). */
export type OpenPptxPreviewRequest = OpenPptxPreviewRequestDto;
export type PptxPreview = OpenPptxPreviewResponseDto;
export type PptxPreviewSessionRequest = PptxPreviewSessionRequestDto;
export type ReadPptxPreviewPdfRequest = ReadPptxPreviewPdfRequestDto;

export interface LoadEditableFileRequest {
  location: Location;
  /** Decode in this WHATWG encoding instead of detecting one (task 0503). */
  encoding?: string;
}
export type EditableFile = LoadEditableFileResponseDto;
export type EditorConfig = EditorConfigDto;
export interface SaveEditableFileRequest {
  location: Location;
  destination?: Location;
  content: string;
  /** Encode in this WHATWG encoding; UTF-8 when omitted (task 0503). */
  encoding?: string;
  lineEnding?: 'lf' | 'crlf' | 'cr';
  byteOrderMark?: boolean;
  expectedRevision: string;
  overwriteConflict: boolean;
}
export type EditableFileSave = SaveEditableFileResponseDto;

/**
 * Searches a single file's content for a substring or regex
 * (`POST /api/v1/files/search`, task 0088), mirroring
 * `fm_transport_dto::SearchInFileRequestDto`.
 */
export interface SearchInFileRequest {
  location: Location;
  query: string;
  regex: boolean;
  caseSensitive: boolean;
  wholeWord: boolean;
  /** WHATWG label of the file's encoding; UTF-8 when omitted. Offsets stay bytes of the file. */
  encoding?: string;
}

/** One match found by a {@link SearchInFileRequest}. */
export type SearchInFileMatch = SearchInFileMatchDto;

/** The result of a {@link SearchInFileRequest}. */
export type SearchInFileResult = SearchInFileResponseDto;

/** Read-only SQLite database viewer contracts (task 0251). */
export type OpenSqliteViewRequest = OpenSqliteViewRequestDto;
export type SqliteView = OpenSqliteViewResponseDto;
export type SqliteViewSessionRequest = SqliteViewSessionRequestDto;
export type QuerySqliteViewRequest = QuerySqliteViewRequestDto;
export type SqliteQueryResult = QuerySqliteViewResponseDto;
export type SqliteCell = SqliteCellDto;
export type SqliteColumnFilter = SqliteColumnFilterDto;
export type SqliteFilterOperator = SqliteFilterOperatorDto;
export type SqliteObject = SqliteObjectDto;
export type SqliteQuerySource = SqliteQuerySourceDto;

/** Provider-neutral read-only structured-data viewer session contracts (task 0100). */
export type OpenStructuredViewRequest = OpenStructuredViewRequestDto;
export type StructuredView = OpenStructuredViewResponseDto;
export type StructuredViewSessionRequest = StructuredViewSessionRequestDto;
export type StructuredViewStatus = StructuredViewStatusDto;
export type UpdateStructuredViewRequest = UpdateStructuredViewRequestDto;
export type ReadStructuredRowsRequest = ReadStructuredRowsRequestDto;
export type StructuredRows = ReadStructuredRowsResponseDto;
export type ReadStructuredJsonWindowRequest = ReadStructuredJsonWindowRequestDto;
export type StructuredJsonWindow = ReadStructuredJsonWindowResponseDto;
export type SearchStructuredRowsRequest = SearchStructuredRowsRequestDto;
export type StructuredRowSearch = SearchStructuredRowsResponseDto;
export type StructuredRow = StructuredRowDto;
export type JsonTokenSpan = JsonTokenSpanDto;

/**
 * Requests a directory's recursive total size (`POST /api/v1/directories/size`, task 0071's
 * Total Commander-style "press a key on a folder to see how much space it consumes" behaviour),
 * mirroring `fm_transport_dto::CalculateFolderSizeRequestDto`.
 */
export interface CalculateFolderSizeRequest {
  location: Location;
}

/** The result of a {@link CalculateFolderSizeRequest}. */
export type CalculateFolderSizeResult = CalculateFolderSizeResponseDto;

/** Checks a batch rename before it runs (task 0524). */
export interface ValidateRenameBatchRequest {
  items: { location: Location; newName: string }[];
}

/** The problems found; empty when the batch can run. */
export type ValidateRenameBatchResult = ValidateRenameBatchResponseDto;

/** Requests the earlier copies of a file or folder kept in storage snapshots (task 0534). */
export interface PreviousVersionsRequest {
  location: Location;
}

/** The earlier copies found, newest snapshot first. */
export type PreviousVersionsResult = PreviousVersionsResponseDto;

/** One cloud version of a file, to restore or to save as a copy (task 0507). */
export type PreviousVersionTarget = PreviousVersionTargetDto;

/** Asks a storage service for a link others can open an item through (task 0507). */
export type CreateShareLinkRequest = CreateShareLinkRequestDto;

/** A share link. */
export type ShareLink = ShareLinkDto;

/** The file a saved copy of a cloud version landed in. */
export type SavedVersionCopy = SavedVersionCopyDto;

/** Requests a recursively computed summary for a local archive file. */
export interface ArchiveSummaryRequest {
  location: Location;
}

/** Content-derived format and recursive archive entry totals. */
export type ArchiveSummaryResult = ArchiveSummaryResponseDto;

/**
 * Requests discovery of a `.app` bundle's related files across the well-known macOS locations
 * (`POST /api/v1/applications/uninstall/discover`, task 0148's uninstall review checklist),
 * mirroring `fm_transport_dto::DiscoverApplicationUninstallCandidatesRequestDto`. Read-only:
 * nothing is deleted by this call.
 */
export interface DiscoverApplicationUninstallCandidatesRequest {
  location: Location;
}

/** The result of a {@link DiscoverApplicationUninstallCandidatesRequest}. */
export type DiscoverApplicationUninstallCandidatesResult =
  DiscoverApplicationUninstallCandidatesResponseDto;

/** One file or folder discovered under a well-known macOS location that appears to belong to the
 * application being uninstalled (task 0148's uninstall review checklist). */
export type ApplicationUninstallCandidate = ApplicationUninstallCandidateDto;

/**
 * Requests removal of a `.app` bundle's pinned Dock icon, if it has one
 * (`POST /api/v1/applications/uninstall/remove-dock-icon`, task 0148 follow-up), mirroring
 * `fm_transport_dto::RemoveApplicationDockIconRequestDto`. Called once the user confirms an
 * uninstall, alongside (not instead of) moving the bundle to the Trash.
 */
export interface RemoveApplicationDockIconRequest {
  location: Location;
}

/** The result of a {@link RemoveApplicationDockIconRequest}: whether a pinned icon was found and
 * removed. `false` is a normal outcome, not a failure - it just means there was none to remove. */
export type RemoveApplicationDockIconResult = RemoveApplicationDockIconResponseDto;

/**
 * The result of `getDiagnostics()` (`GET /api/v1/diagnostics`, spec §30), mirroring
 * `fm_transport_dto::DiagnosticsDto`. `diagnosticsFromDto` (features/diagnostics/diagnostics.ts)
 * still does its own defensive parsing on top of this, since the DTO is also the input to that
 * conversion from untyped JSON in older call sites.
 */
export type DiagnosticsResult = DiagnosticsDto;

/**
 * Requests a file's git commit history (`POST /api/v1/files/git-history`), for the Alt+Space
 * metadata panel's history section (task 0135), mirroring
 * `fm_transport_dto::GetFileGitHistoryRequestDto`.
 */
export interface GitFileHistoryRequest {
  location: Location;
}

/** One commit touching a file, newest first. */
export type GitLogEntry = GitLogEntryDto;

/** The result of a {@link GitFileHistoryRequest}: empty when the file has no history to show. */
export type GitFileHistoryResult = GetFileGitHistoryResponseDto;

/** The two sides to compare: `HEAD` against the file, or one commit against its parent. */
export type GitFileDiffRequest = GitFileDiffRequestDto;

export type GitFileDiffResult = GitFileDiffResponseDto;

/** Stages (`staged`) or unstages entries of one working tree. */
export interface GitStageRequest {
  locations: readonly Location[];
  staged: boolean;
}

/** Restores a file from `HEAD`; its content goes to the trash first. */
export interface GitDiscardRequest {
  location: Location;
}

export interface GitStagedRequest {
  location: Location;
}

/** What the next commit would contain, and the last commit's message to amend. */
export type GitStagedResult = GitStagedResponseDto;

/** The options of a `gitCommit` operation. */
export type GitCommit = GitCommitDto;

/** Asks for the git state of the working tree that owns a folder or file (task 0331). */
export interface GitRepositoryRequest {
  location: Location;
}

/** A working tree's branches and how far the current branch is from its upstream. */
export type GitRepositoryState = GitRepositoryDto;

/** The git state for a folder; `repository` is absent outside a git working tree. */
export type GitRepositoryResult = GetGitRepositoryResponseDto;

/** Switches a working tree to a local branch (task 0331). */
export interface SwitchGitBranchRequest {
  location: Location;
  branch: string;
}

/** Whether the branch is now checked out; a refusal lists the paths with conflicting changes. */
export type SwitchGitBranchResult = SwitchGitBranchResponseDto;

/**
 * Starts a recursive, cancellable directory comparison
 * (`POST /api/v1/comparisons`, task 0075), mirroring
 * `fm_transport_dto::StartComparisonRequestDto`.
 */
export interface StartComparisonRequest {
  workspaceId: string;
  left: Location;
  right: Location;
  criteria: ComparisonCriteria;
  showHidden?: boolean;
  /** Pair names that differ only in case; unset follows the platform (task 0514). */
  caseInsensitive?: boolean;
  /** Modification times closer than this many seconds are equal; unset is 2. */
  timestampToleranceSeconds?: number;
  /** Treat a difference of exactly one hour as equal. */
  ignoreHourShift?: boolean;
}

/** Identifies a started comparison, mirroring `fm_transport_dto::StartComparisonResponseDto`. */
export interface StartComparisonResult {
  comparisonId: string;
}

/**
 * A bounded, optionally differences-only page of a comparison's results
 * (`GET /api/v1/comparisons/{comparisonId}`), mirroring
 * `fm_transport_dto::ComparisonPageDto`.
 */
export interface ComparisonPage {
  comparisonId: string;
  left: Location;
  right: Location;
  criteria: ComparisonCriteria;
  offset: number;
  limit: number;
  total: number;
  entries: ComparisonEntry[];
  isComplete: boolean;
  warningsCount: number;
}

/** Converts the wire DTO into the frontend model. */
export function comparisonPageFromDto(dto: ComparisonPageDto): ComparisonPage {
  return {
    comparisonId: dto.comparisonId,
    left: dto.left,
    right: dto.right,
    criteria: dto.criteria,
    offset: dto.offset,
    limit: dto.limit,
    total: dto.total,
    entries: dto.entries.map(comparisonEntryFromDto),
    isComplete: dto.isComplete,
    warningsCount: dto.warningsCount,
  };
}

/**
 * Starts a cancellable checksum job over a selection
 * (`POST /api/v1/checksums`, task 0077), mirroring
 * `fm_transport_dto::StartChecksumRequestDto`.
 */
export interface StartChecksumRequest {
  workspaceId: string;
  entries: Location[];
  algorithms: ChecksumAlgorithm[];
}

/** Identifies a started checksum job. */
export interface StartChecksumResult {
  jobId: string;
}

/**
 * Writes a job's results to a checksum file on disk
 * (`POST /api/v1/checksums/{jobId}/save`, task 0077). Saving goes through the
 * backend's provider `WRITE` path rather than a host-native save dialog, so
 * both hosts create files by the same audited route (spec §35).
 */
export interface SaveChecksumFileRequest {
  destination: Location;
  algorithm: ChecksumAlgorithm;
  overwrite?: boolean;
}

/**
 * Starts a cancellable duplicate scan across one or more roots
 * (`POST /api/v1/duplicate-scans`, task 0077).
 */
export interface StartDuplicateScanRequest {
  workspaceId: string;
  roots: Location[];
  showHidden?: boolean;
  includeEmptyFiles?: boolean;
}

/** Identifies a started duplicate scan. */
export interface StartDuplicateScanResult {
  scanId: string;
}

/**
 * Proposes a sync plan from a comparison's current results
 * (`POST /api/v1/comparisons/{comparisonId}/sync-plan`, task 0075).
 */
export interface GenerateSyncPlanRequest {
  mode: SyncMode;
  /** Glob patterns a path must match; empty or omitted admits every path (task 0161). */
  include?: readonly string[];
  /** Glob patterns whose matches (and descendants) are never planned. */
  exclude?: readonly string[];
}

/** A proposed sync plan, mirroring `fm_transport_dto::SyncPlanDto`. */
export interface SyncPlan {
  comparisonId: string;
  items: SyncPlanItem[];
}

/** Converts the wire DTO into the frontend model. */
export function syncPlanFromDto(dto: SyncPlanDto): SyncPlan {
  return {
    comparisonId: dto.comparisonId,
    items: dto.items.map(syncPlanItemFromDto),
  };
}

/**
 * Applies a (possibly user-edited) sync plan
 * (`POST /api/v1/comparisons/{comparisonId}/apply-sync-plan`, task 0075).
 */
export interface ApplySyncPlanRequest {
  items: readonly SyncPlanItem[];
  /** Conflict policy for copy rows whose destination exists; omitted means `overwrite`. */
  conflictPolicy?: ConflictPolicy;
}

/** The operations started by applying a sync plan. */
export interface ApplySyncPlanResult {
  operationIds: readonly OperationId[];
}
