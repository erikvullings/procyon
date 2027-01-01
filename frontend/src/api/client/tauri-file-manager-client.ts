import { getVersion } from '@tauri-apps/api/app';
import {
  Channel,
  convertFileSrc,
  type InvokeArgs,
  invoke as tauriInvoke,
} from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { openUrl } from '@tauri-apps/plugin-opener';
import type {
  AcceptSemanticInstallationOfferRequest,
  ActionDescriptor,
  ActionResult,
  AgentCheckpoint,
  AgentFrictionReport,
  AgentLesson,
  AgentLessonStatus,
  AgentLessons,
  AgentRewindReport,
  AnalystDecisionAck,
  AnalyzeCorpusThemesRequest,
  AnalyzeVocabularyThemesRequest,
  ApplyAnalystExamplesRequest,
  ApplyAnalystExamplesResponse,
  ApplySyncPlanRequest,
  ApplySyncPlanResult,
  AppUpdateCheck,
  AppUpdateCheckOptions,
  AppUpdateProgress,
  ArchiveCredentialRequest,
  ArchiveEdit,
  ArchiveSummaryRequest,
  ArchiveSummaryResult,
  AssignFileTagRequest,
  AttachSemanticVocabularyRequest,
  AttributeChangePreview,
  AttributeScope,
  AudioTags,
  BackendEvent,
  BeginOneDriveAuthorizationResponse,
  BestSentence,
  BestSentenceRequest,
  CalculateFolderSizeRequest,
  CalculateFolderSizeResult,
  CancelKnowledgeAnswerRequest,
  CancelKnowledgeSearchRequest,
  CancelLabellingJobRequest,
  Case,
  ChatConversation,
  ChatConversationSummary,
  ChatFiles,
  ChatReplyEvent,
  ChatReplyRequest,
  ChatSkill,
  CheckpointSemanticModelMigrationRequest,
  ChecksumAlgorithm,
  ChecksumFile,
  ChecksumPage,
  CompareDiskUsageScanRequest,
  ComparisonPage,
  CompleteSemanticModelMigrationRequest,
  ConceptAnalysis,
  ConceptAnalysisRequest,
  ConceptRecords,
  ConceptRecordsRequest,
  ConceptReviewSample,
  ConfirmSemanticEnrolmentRequest,
  ConfirmSemanticExclusionRequest,
  ConfirmSemanticIndexRemovalRequest,
  ConfirmSemanticModelMigrationRequest,
  Connection,
  ConnectionId,
  CorpusThemeSources,
  CorpusThemeStatus,
  CorpusThemesResponse,
  CreateConnectionRequest,
  CreateFaviconRequest,
  CreateFaviconResult,
  CreateFileTagRequest,
  CreateSemanticIndexRemovalPlanRequest,
  CreateSemanticInstallationOfferRequest,
  CreateShareLinkRequest,
  CreateWorkspaceRequest,
  DeleteFileTagRequest,
  DeleteLlmProfileRequest,
  DeleteRagConversationRequest,
  DeleteSavedDiskUsageScanRequest,
  DeleteSemanticVocabularyImpact,
  DetectedLlmServer,
  DiagnosticsResult,
  DiffRow,
  DirectorySnapshot,
  DiscoverApplicationUninstallCandidatesRequest,
  DiscoverApplicationUninstallCandidatesResult,
  DiskUsageComparison,
  DocumentSummary,
  DocumentSummaryPreview,
  DocxPreview,
  DocxPreviewResource,
  DocxPreviewSessionRequest,
  DraftNoteRequest,
  DuplicatePage,
  EditableFile,
  EditableFileSave,
  EnableFacesRequest,
  EncryptedFolder,
  EncryptedFolderInspection,
  EncryptedFolderProof,
  EncryptedFolders,
  EntryMetadata,
  EntryMetadataRequest,
  EntrySummary,
  ExecuteKnowledgeSearchRequest,
  ExportCaseRequest,
  ExportCorpusThemesRequest,
  ExportCorpusThemesResponse,
  ExportedCase,
  FaceClusterPage,
  FaceDetail,
  FacesComponentStatus,
  FileApprovalAnswer,
  FileAssistantEvent,
  FileAssistantRequest,
  FileDiffOptions,
  FileDiffResult,
  FileRangeChunk,
  FileTag,
  FileTagsRequest,
  FileTagsResult,
  FileTemplateEntry,
  FinderTags,
  FindLinkReplacementsRequest,
  FindLinkReplacementsResult,
  FrontendDiagnostic,
  GenerateDocumentSummaryRequest,
  GeneratedImageBytes,
  GeneratedImageBytesDto,
  GenerateImagesRequest,
  GenerateKnowledgeAnswerRequest,
  GenerateRagAnswerRequest,
  GenerateRagAnswerResponse,
  GenerateSyncPlanRequest,
  GeoConversionReport,
  GeocodeResponse,
  GeoDocument,
  GeoMessage,
  GeoMinify,
  GeoMinifyPreview,
  GeoReadOptions,
  GeoTargetFormat,
  GetCorpusThemeSourcesRequest,
  GetCorpusThemeStatusRequest,
  GetDocumentSummaryRequest,
  GetSemanticFolderStatusRequest,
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
  ImageBatch,
  ImageGenerationProgress,
  ImageGpsEntry,
  ImageMetadata,
  ImagePrompt,
  ImageSummary,
  ImportSemanticLocalModelRequest,
  InspectAttributesResult,
  InspectSemanticJsonlRequest,
  InspectSplitSetResult,
  InstallSemanticWorkerPatchRequest,
  InterruptedTransfers,
  InvokeActionRequest,
  KnowledgeAnswer,
  KnowledgeCapabilities,
  KnowledgeQueryInterpretation,
  KnowledgeRoot,
  KnowledgeSearchPlan,
  KnowledgeSearchResult,
  KnowledgeSourceLocation,
  LabellingJobs,
  LanConflictPolicy,
  LanReceive,
  LanShare,
  LanStatus,
  LaunchReveal,
  LinkDoctorPage,
  LinkOptions,
  LinkOptionsRequest,
  ListCasesRequest,
  ListDirectoryRequest,
  ListFileTagsResult,
  ListKnowledgeRootsRequest,
  ListSavedDiskUsageScansRequest,
  ListSavedDiskUsageScansResult,
  LlmDiscoveryChoice,
  LlmDiscoveryStatus,
  LlmEndpointLocality,
  LlmModelLimits,
  LlmProfile,
  LlmProfileExport,
  LlmProfilePreset,
  LlmProfileTestResult,
  LlmRole,
  LlmRoles,
  LoadEditableFileRequest,
  Location,
  ManifestCheck,
  McpServerStatus,
  MoveSemanticDataRequest,
  MusicDuplicatePage,
  NavigateRequest,
  NetworkHosts,
  Note,
  NoteAttachment,
  NoteBacklinks,
  NoteDraft,
  NoteList,
  NoteRenamePreview,
  NotesPreferences,
  NotesSearchResult,
  NotesSetup,
  NoteTarget,
  OneDriveAuthorizationAttempt,
  OneDriveDriveOptions,
  OpenDocxPreviewRequest,
  OpenPptxPreviewRequest,
  OpenSqliteViewRequest,
  OpenStructuredViewRequest,
  Operation,
  OperationCompanions,
  OperationId,
  OperationKind,
  OverruleStanceRequest,
  ParseKnowledgeQueryRequest,
  PhotoBrief,
  PhotoClusterOptions,
  PhotoClusters,
  PhotoCulling,
  PhotoEstimate,
  PhotoExclusionResult,
  PhotoFailuresPage,
  PhotoHit,
  PhotoJobProgress,
  PhotoOrphansPage,
  PhotoRecord,
  PhotoSourceFilter,
  PhotoSourcePage,
  PhotoSourceSelection,
  PhotoWriteBackOptions,
  PhotoWriteBackPreview,
  PlanKnowledgeSearchRequest,
  PlanSemanticExclusionRequest,
  PlanSemanticModelMigrationRequest,
  PluginDescriptor,
  PluginId,
  PluginLogEntry,
  PluginPreviewResult,
  PptxPreview,
  PptxPreviewSessionRequest,
  PreviewDocumentSummaryRequest,
  PreviewRagRequest,
  PreviewSemanticEnrolmentRequest,
  PreviousVersionsRequest,
  PreviousVersionsResult,
  PreviousVersionTarget,
  ProposedConcept,
  ProposeThemeConceptRequest,
  QuerySqliteViewRequest,
  RagPreview,
  ReadDocxPreviewResourceRequest,
  ReadFileRangeRequest,
  ReadPptxPreviewPdfRequest,
  ReadStructuredJsonWindowRequest,
  ReadStructuredRowsRequest,
  RecordAnalystDecisionRequest,
  RejectFacesResult,
  RememberAgentLessonRequest,
  RememberedArchivePasswordRequest,
  RemoveApplicationDockIconRequest,
  RemoveApplicationDockIconResult,
  RemoveFacesResult,
  ResolveArchiveEditRequest,
  ResolveConflictRequest,
  ResolvedRagCitation,
  ResolveKnowledgeSourceRequest,
  ResolveMetadataTokensRequest,
  ResolveMetadataTokensResult,
  ResolveRagCitationRequest,
  ResumeSemanticCleanupRequest,
  ReviewConceptCandidateRequest,
  RewindAgentFilesRequest,
  RuntimeCapabilities,
  SampleConceptHitsRequest,
  SaveChecksumFileRequest,
  SaveDiskUsageScanRequest,
  SavedChecksumFile,
  SavedDiskUsageScan,
  SavedRagConversation,
  SavedVersionCopy,
  SaveEditableFileRequest,
  SaveGeneratedImageRequest,
  SaveGeneratedImageResponse,
  SaveLlmProfileRequest,
  SaveLlmRoleRequest,
  SaveRagConversationRequest,
  ScanDiskUsageRequest,
  SearchInFileRequest,
  SearchInFileResult,
  SearchNotesRequest,
  SearchStructuredRowsRequest,
  SemanticComponentCapabilities,
  SemanticComponentStatus,
  SemanticDataMoveReceipt,
  SemanticEnrolmentPreview,
  SemanticExclusionPlan,
  SemanticFolderStatus,
  SemanticIndexRemovalPlan,
  SemanticIndexRemovalReceipt,
  SemanticInstallationOffer,
  SemanticInstallReceipt,
  SemanticJsonlInspection,
  SemanticLibraryCapabilities,
  SemanticLibraryRevisionRequest,
  SemanticLibraryStatus,
  SemanticModelMigrationPlan,
  SemanticModelMigrationProgress,
  SemanticModelProfile,
  SemanticModelSelection,
  SemanticOcrJob,
  SemanticOcrStatus,
  SemanticUninstallReceipt,
  SemanticVocabulary,
  SemanticWorkerPatchResponse,
  SetDirectoryWatchesRequest,
  SetPaneActivityRequest,
  Settings,
  SettingsBackup,
  SettingsImportChoice,
  SettingsSection,
  SettingsSectionPreview,
  ShareLink,
  ShellIntegration,
  ShellIntegrationStatus,
  SkosDocument,
  SnapshotJobPage,
  SpotlightComment,
  SqliteQueryResult,
  SqliteView,
  SqliteViewSessionRequest,
  SshConfigImportResult,
  SshConfigPreview,
  Stance,
  StanceJobRequest,
  StanceJobStatus,
  StartChecksumRequest,
  StartChecksumResult,
  StartComparisonRequest,
  StartComparisonResult,
  StartDuplicateScanRequest,
  StartDuplicateScanResult,
  StartLinkDoctorScanRequest,
  StartLinkDoctorScanResult,
  StartMusicDuplicateScanRequest,
  StartMusicDuplicateScanResult,
  StartOperationRequest,
  StartPhotoWriteBackResult,
  StartSearchRequest,
  StartSearchResult,
  StartSemanticOcrRemediationRequest,
  StartSnapshotJobRequest,
  StartSnapshotJobResult,
  StructuredJsonWindow,
  StructuredRowSearch,
  StructuredRows,
  StructuredView,
  StructuredViewSessionRequest,
  StructuredViewStatus,
  SwitchGitBranchRequest,
  SwitchGitBranchResult,
  SyncPlan,
  SystemLocation,
  ThemeGaps,
  ThemeGapsRequest,
  TransferConflicts,
  TrashItem,
  UninstallSemanticComponentsRequest,
  Unsubscribe,
  UpdateCaseRequest,
  UpdateConnectionRequest,
  UpdateFileTagRequest,
  UpdateGemmaMediaRequest,
  UpdateSemanticEligibilityOverridesRequest,
  UpdateSemanticRootWorkspacesRequest,
  UpdateSemanticVocabularyLabellingRequest,
  UpdateStructuredViewRequest,
  ValidateRenameBatchRequest,
  ValidateRenameBatchResult,
  VaultImportPreview,
  VaultItem,
  VaultItemDraft,
  VaultItemSummary,
  VaultPasswordOptions,
  VaultSecretTarget,
  VaultStatus,
  VaultTotpCode,
  VerificationReport,
  VerifyConceptHitsRequest,
  VerifyConceptHitsResponse,
  VerifyManifestRequest,
  VocabularyThemesResponse,
  Volume,
  WorkspaceCommand,
  WorkspaceId,
  WorkspaceProjection,
  WorkspaceSummary,
} from '../../models';
import type { AutomationRule, RuleActivity, RuleDryRun } from '../../models/automation-rule';
import { checksumPageFromDto } from '../../models/checksum';
import { syncPlanItemToDto } from '../../models/comparison';
import { entryMetadataFromDto, entrySummaryFromDto } from '../../models/entry';
import type { NameIndex, NameIndexChoice } from '../../models/name-index';
import { photoHitFromDto, sourceFilterBody } from '../../models/photos';
import type { Recipe, RecipePreview, RecipeRequest, RecipeRun } from '../../models/recipe';
import { directorySnapshotFromDto } from '../../models/snapshot';
import type { ToolbarLayout } from '../../models/toolbar-layout';
import {
  type ReadVideoSubtitleRequest,
  type VideoDescription,
  type VideoSegment,
  videoSegmentQuery,
} from '../../models/video';
import type { OrganizerRequest, OrganizerResponse } from '../../models/watched-folders';
import { workspaceProjectionFromDto } from '../../models/workspace';
import { perfEnd, perfStart, setPerfSink } from '../../utilities/perf';
import { TauriEventStream } from '../events/tauri-event-stream';
import { desktopHostRequiredError } from '../fetch-mutator';
import type { ChecksumPageDto } from '../generated/models/checksumPageDto';
import type { DirectorySnapshotDto } from '../generated/models/directorySnapshotDto';
import type { EntryMetadataDto } from '../generated/models/entryMetadataDto';
import type { EntrySummaryDto } from '../generated/models/entrySummaryDto';
import type { HydrationOutcomeDto } from '../generated/models/hydrationOutcomeDto';
import type { OperationDto } from '../generated/models/operationDto';
import type { SemanticVocabularyDto } from '../generated/models/semanticVocabularyDto';
import type { SettingsDto } from '../generated/models/settingsDto';
import type { StartPhotoWriteBackResponseDto } from '../generated/models/startPhotoWriteBackResponseDto';
import type { ToolbarLayoutDto } from '../generated/models/toolbarLayoutDto';
import type { TrashItemDto } from '../generated/models/trashItemDto';
import type { WorkspaceDto } from '../generated/models/workspaceDto';
import type { UploadFileOptions } from './browser-transfer';
import type { NativeDragEvent } from './client-types';
import { delegateMethods } from './compose-clients';
import type { ClipboardSnapshot } from './connection-client';
import type { DocumentPreviewClient } from './document-preview-client';
import type { FileManagerClient, NativeFileDrop } from './file-manager-client';
import { trustedOneDriveAuthorizationUrl } from './onedrive-authorization-url';
import { operationFromDto } from './operation-mapping';
import type { PhotoJobOptions } from './photos-client';
import { semanticVocabularyFromDto } from './semantic-vocabulary-mapping';
import { settingsFromDto, settingsToDto } from './settings-mapping';
import { toCommandError } from './tauri-command-error';
import { TauriDocumentPreviewClient } from './tauri-document-preview-client';
import { tauriTerminalClient } from './tauri-terminal-client';
import { tauriWindowHost } from './tauri-window-host';
import { toolbarLayoutFromDto, toolbarLayoutToDto } from './toolbar-layout-mapping';
import { trashItemFromDto } from './trash-item';
import { fetchVideoSegment } from './video-transport';
import type { ImageRenditionOptions } from './workspace-client';

/** Measures at or above this are written to the desktop log; `settings*` measures always are. */
const SLOW_MEASURE_MS = 150;
/** The UI thread should come back from a 100 ms timer well within this; more means it was blocked. */
const UI_STALL_MS = 300;

/** Forwards slow frontend measures to the backend log so they line up with `fm_perf` entries. */
function installPerfLogging(): void {
  setPerfSink((name, durationMs, detail) => {
    if (durationMs < SLOW_MEASURE_MS && !name.startsWith('settings') && !name.startsWith('stat-')) {
      return;
    }
    void tauriInvoke('log_perf_event', {
      name,
      durationMs,
      detail: detail === undefined ? '' : JSON.stringify(detail),
    }).catch(() => undefined);
  });
  // WebKit has no Long Tasks API, so detect a blocked UI thread by timer drift instead.
  let expected = performance.now() + 100;
  setInterval(() => {
    // A test environment can be torn down while the timer is still alive.
    if (typeof document === 'undefined') return;
    const now = performance.now();
    const drift = now - expected;
    expected = now + 100;
    // WebKit throttles timers to about 1 Hz in a background window, which looks like a stall but
    // is not one: only a focused window's drift says anything about a blocked UI thread.
    if (document.hasFocus() && !document.hidden && drift >= UI_STALL_MS) {
      void tauriInvoke('log_perf_event', {
        name: 'ui-stall',
        durationMs: drift,
        detail: '',
      }).catch(() => undefined);
    }
  }, 100);
}

/**
 * `invoke`, rejecting with an `Error` that carries the backend's message.
 *
 * With a `signal`, the call honours cancellation the way the HTTP adapter does: an already-aborted
 * signal rejects before the command is sent, and an abort while the command runs rejects with the
 * signal's reason (an `AbortError`). The Rust command itself keeps running to completion; only the
 * frontend stops waiting for it, so cancel mutations through their own job-cancel command, not by
 * aborting the request.
 */
async function invoke<T>(command: string, args?: InvokeArgs, signal?: AbortSignal): Promise<T> {
  signal?.throwIfAborted();
  const started = perfStart();
  try {
    const call = args === undefined ? tauriInvoke<T>(command) : tauriInvoke<T>(command, args);
    return await (signal === undefined ? call : rejectOnAbort(call, signal));
  } catch (rejection) {
    if (signal?.aborted === true && rejection === signal.reason) throw rejection;
    throw toCommandError(command, rejection);
  } finally {
    perfEnd(`invoke:${command}`, started);
  }
}

/** Settles with `promise`, or rejects with the signal's reason as soon as it aborts. */
function rejectOnAbort<T>(promise: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(signal.reason);
    signal.addEventListener('abort', onAbort, { once: true });
    promise.then(resolve, reject).finally(() => signal.removeEventListener('abort', onAbort));
  });
}

async function invokeCancellableRag<T>(
  command: 'preview_rag' | 'generate_rag_answer',
  request: PreviewRagRequest | GenerateRagAnswerRequest,
  signal?: AbortSignal,
): Promise<T> {
  signal?.throwIfAborted();
  const operationId = crypto.randomUUID();
  const cancel = () => {
    void invoke<void>('cancel_rag', { operationId }).catch((error: unknown) => {
      console.warn('Failed to cancel grounded Ask operation', error);
    });
  };
  signal?.addEventListener('abort', cancel, { once: true });
  try {
    return await invoke<T>(command, { request, operationId });
  } catch (error) {
    if (signal?.aborted) {
      throw new DOMException('Grounded Ask operation was cancelled', 'AbortError');
    }
    throw error;
  } finally {
    signal?.removeEventListener('abort', cancel);
  }
}

/** An update the desktop host offered, as serialised by its `check_app_update` command. */
interface AppUpdateMetadata {
  readonly currentVersion: string;
  readonly version: string;
  readonly body: string | null;
}

/** Download events the desktop host streams while it installs an update. */
type AppUpdateDownloadEvent =
  | { readonly event: 'Started'; readonly data: { readonly contentLength: number | null } }
  | { readonly event: 'Progress'; readonly data: { readonly chunkLength: number } }
  | { readonly event: 'Finished' };

/** A desktop command cannot be aborted from here, so the backend is told to drop the work. */
async function invokeStoppable<T>(
  command: string,
  args: Record<string, unknown>,
  signal: AbortSignal | undefined,
): Promise<T> {
  const requestId = crypto.randomUUID();
  const cancel = () => {
    void invoke<void>('cancel_thumbnail', { requestId }).catch((error: unknown) => {
      console.warn(`Failed to cancel ${command}`, error);
    });
  };
  signal?.addEventListener('abort', cancel, { once: true });
  try {
    return await invoke<T>(command, { ...args, requestId }, signal);
  } finally {
    signal?.removeEventListener('abort', cancel);
  }
}

/**
 * Tauri transport adapter, calling `FileManagerService` through `invoke` (spec §11, §12). Every
 * command goes through the local `invoke`, which honours an `AbortSignal` (the frontend stops
 * waiting; the Rust command runs on). The window host and embedded terminal are the Tauri
 * implementations in `tauri-window-host.ts` and `tauri-terminal-client.ts`.
 */
export interface TauriFileManagerClient extends DocumentPreviewClient {}

// biome-ignore lint/suspicious/noUnsafeDeclarationMerging: `delegateMethods` installs these methods.
export class TauriFileManagerClient implements FileManagerClient {
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly documentPreviewClient = new TauriDocumentPreviewClient(invoke);
  readonly supportsAppUpdates = true;
  readonly supportsAppDataRemoval = true;
  readonly windowHost = tauriWindowHost;
  readonly terminal = tauriTerminalClient;

  openExternalUrl(url: string): Promise<void> {
    return openUrl(url);
  }
  private readonly eventStream = new TauriEventStream();
  readonly connection = this.eventStream.status;

  constructor() {
    installPerfLogging();
  }

  cacheArchivePassword(request: ArchiveCredentialRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('cache_archive_password', { request }, signal);
  }

  async useRememberedArchivePassword(
    request: RememberedArchivePasswordRequest,
    signal?: AbortSignal,
  ): Promise<boolean> {
    const result = await invoke<{ applied: boolean }>(
      'use_remembered_archive_password',
      { request },
      signal,
    );
    return result.applied;
  }

  listArchiveEdits(signal?: AbortSignal): Promise<ArchiveEdit[]> {
    return invoke<ArchiveEdit[]>('list_archive_edits', undefined, signal);
  }

  resolveArchiveEdit(request: ResolveArchiveEditRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('resolve_archive_edit', { request }, signal);
  }

  async getRuntimeCapabilities(signal?: AbortSignal): Promise<RuntimeCapabilities> {
    return invoke<RuntimeCapabilities>('get_runtime_capabilities', undefined, signal);
  }

  async getSemanticComponentCapabilities(
    signal?: AbortSignal,
  ): Promise<SemanticComponentCapabilities> {
    return invoke<SemanticComponentCapabilities>(
      'get_semantic_component_capabilities',
      undefined,
      signal,
    );
  }

  async getSemanticComponentStatus(signal?: AbortSignal): Promise<SemanticComponentStatus> {
    return invoke<SemanticComponentStatus>('get_semantic_component_status', undefined, signal);
  }

  async listSemanticComponentProfiles(signal?: AbortSignal): Promise<SemanticModelProfile[]> {
    return invoke<SemanticModelProfile[]>('list_semantic_component_profiles', undefined, signal);
  }

  async getGemmaLibrarySetup(
    signal?: AbortSignal,
  ): Promise<import('../../models/semantic-components').GemmaLibrarySetup | null> {
    return invoke('get_semantic_gemma_library_setup', undefined, signal);
  }

  async initializeGemmaLibrary(
    request: import('../../models/semantic-components').InitializeGemmaLibraryRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('initialize_semantic_gemma_library', { request }, signal);
  }

  async createSemanticComponentInstallationOffer(
    request: CreateSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallationOffer> {
    return invoke<SemanticInstallationOffer>(
      'create_semantic_component_installation_offer',
      {
        request,
      },
      signal,
    );
  }

  async acceptSemanticComponentInstallationOffer(
    request: AcceptSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallReceipt> {
    return invoke<SemanticInstallReceipt>(
      'accept_semantic_component_installation_offer',
      {
        request,
      },
      signal,
    );
  }

  async pauseSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    return invoke<void>('pause_semantic_component_indexing', undefined, signal);
  }

  async resumeSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    return invoke<void>('resume_semantic_component_indexing', undefined, signal);
  }

  async createSemanticComponentIndexRemovalPlan(
    request: CreateSemanticIndexRemovalPlanRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalPlan> {
    return invoke<SemanticIndexRemovalPlan>(
      'create_semantic_component_index_removal_plan',
      {
        request,
      },
      signal,
    );
  }

  async confirmSemanticComponentIndexRemoval(
    request: ConfirmSemanticIndexRemovalRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalReceipt> {
    return invoke<SemanticIndexRemovalReceipt>(
      'confirm_semantic_component_index_removal',
      {
        request,
      },
      signal,
    );
  }

  async moveSemanticComponentData(
    request: MoveSemanticDataRequest,
    signal?: AbortSignal,
  ): Promise<SemanticDataMoveReceipt> {
    return invoke<SemanticDataMoveReceipt>('move_semantic_component_data', { request }, signal);
  }

  async uninstallSemanticComponents(
    request: UninstallSemanticComponentsRequest,
    signal?: AbortSignal,
  ): Promise<SemanticUninstallReceipt> {
    return invoke<SemanticUninstallReceipt>('uninstall_semantic_components', { request }, signal);
  }

  async installSemanticComponentWorkerPatch(
    request: InstallSemanticWorkerPatchRequest,
    signal?: AbortSignal,
  ): Promise<SemanticWorkerPatchResponse> {
    return invoke<SemanticWorkerPatchResponse>(
      'install_semantic_component_worker_patch',
      {
        request,
      },
      signal,
    );
  }

  async importSemanticComponentLocalModel(
    request: ImportSemanticLocalModelRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return invoke<SemanticModelMigrationPlan>(
      'import_semantic_component_local_model',
      { request },
      signal,
    );
  }

  async planSemanticComponentModelMigration(
    request: PlanSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return invoke<SemanticModelMigrationPlan>(
      'plan_semantic_component_model_migration',
      {
        request,
      },
      signal,
    );
  }

  async confirmSemanticComponentModelMigration(
    request: ConfirmSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return invoke<SemanticModelMigrationProgress>(
      'confirm_semantic_component_model_migration',
      {
        request,
      },
      signal,
    );
  }

  async checkpointSemanticComponentModelMigration(
    request: CheckpointSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return invoke<SemanticModelMigrationProgress>(
      'checkpoint_semantic_component_model_migration',
      {
        request,
      },
      signal,
    );
  }

  async completeSemanticComponentModelMigration(
    request: CompleteSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelSelection> {
    return invoke<SemanticModelSelection>(
      'complete_semantic_component_model_migration',
      {
        request,
      },
      signal,
    );
  }

  async getSemanticOcrStatus(signal?: AbortSignal): Promise<SemanticOcrStatus> {
    return invoke<SemanticOcrStatus>('get_semantic_ocr_status', undefined, signal);
  }

  async setSemanticOcrConsent(enabled: boolean, signal?: AbortSignal): Promise<SemanticOcrStatus> {
    return invoke<SemanticOcrStatus>(
      'set_semantic_ocr_consent',
      {
        request: { enabled },
      },
      signal,
    );
  }

  async setSemanticOcrReplaceOriginal(
    enabled: boolean,
    signal?: AbortSignal,
  ): Promise<SemanticOcrStatus> {
    return invoke<SemanticOcrStatus>(
      'set_semantic_ocr_replace_original',
      {
        request: { enabled },
      },
      signal,
    );
  }

  async startSemanticOcrRemediation(
    request: StartSemanticOcrRemediationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticOcrJob> {
    return invoke<SemanticOcrJob>('start_semantic_ocr_remediation', { request }, signal);
  }

  async cancelSemanticOcrRemediation(jobId: string, signal?: AbortSignal): Promise<SemanticOcrJob> {
    return invoke<SemanticOcrJob>(
      'cancel_semantic_ocr_remediation',
      {
        request: { jobId },
      },
      signal,
    );
  }

  async getSemanticLibraryCapabilities(signal?: AbortSignal): Promise<SemanticLibraryCapabilities> {
    return invoke<SemanticLibraryCapabilities>(
      'get_semantic_library_capabilities',
      undefined,
      signal,
    );
  }

  async getSemanticLibraryStatus(signal?: AbortSignal): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('get_semantic_library_status', undefined, signal);
  }

  async updateGemmaMedia(
    request: UpdateGemmaMediaRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('update_gemma_media', { request }, signal);
  }

  async rescanSemanticRoot(rootId: string, signal?: AbortSignal): Promise<void> {
    await invoke<void>('rescan_semantic_root', { rootId }, signal);
  }

  async dismissSemanticFailedSources(rootId: string, signal?: AbortSignal): Promise<void> {
    await invoke<void>('dismiss_semantic_failed_sources', { rootId }, signal);
  }

  async listSemanticVocabularies(signal?: AbortSignal): Promise<readonly SemanticVocabulary[]> {
    const vocabularies = await invoke<SemanticVocabularyDto[]>(
      'list_semantic_vocabularies',
      undefined,
      signal,
    );
    return vocabularies.map(semanticVocabularyFromDto);
  }

  inspectSemanticVocabulary(document: string, signal?: AbortSignal): Promise<SkosDocument> {
    return invoke<SkosDocument>('inspect_semantic_vocabulary', { request: { document } }, signal);
  }

  async importSemanticVocabulary(
    document: string,
    scheme?: string,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await invoke<SemanticVocabularyDto>(
      'import_semantic_vocabulary',
      {
        request: { document, ...(scheme === undefined ? {} : { scheme }) },
      },
      signal,
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async updateSemanticVocabularyLabelling(
    request: UpdateSemanticVocabularyLabellingRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await invoke<SemanticVocabularyDto>(
      'update_semantic_vocabulary_labelling',
      { request },
      signal,
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async exportSemanticVocabulary(vocabularyId: string, signal?: AbortSignal): Promise<string> {
    const response = await invoke<{ skosJson: string }>(
      'export_semantic_vocabulary',
      {
        request: { vocabularyId },
      },
      signal,
    );
    return response.skosJson;
  }

  async attachSemanticVocabulary(
    request: AttachSemanticVocabularyRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await invoke<SemanticVocabularyDto>(
      'attach_semantic_vocabulary',
      { request },
      signal,
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async reviewSemanticConceptCandidate(
    request: ReviewConceptCandidateRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await invoke<SemanticVocabularyDto>(
      'review_semantic_concept_candidate',
      { request },
      signal,
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async deleteSemanticVocabulary(
    vocabularyId: string,
    confirmAffected: boolean,
    signal?: AbortSignal,
  ): Promise<DeleteSemanticVocabularyImpact> {
    return invoke<DeleteSemanticVocabularyImpact>(
      'delete_semantic_vocabulary',
      {
        request: { vocabularyId, confirmAffected },
      },
      signal,
    );
  }

  async getSemanticFolderStatus(
    request: GetSemanticFolderStatusRequest,
    signal?: AbortSignal,
  ): Promise<SemanticFolderStatus> {
    return invoke<SemanticFolderStatus>('get_semantic_folder_status', { request }, signal);
  }

  async inspectSemanticJsonlFile(
    request: InspectSemanticJsonlRequest,
    signal?: AbortSignal,
  ): Promise<SemanticJsonlInspection> {
    return invoke<SemanticJsonlInspection>('inspect_semantic_jsonl_file', { request }, signal);
  }

  async previewSemanticEnrolment(
    request: PreviewSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticEnrolmentPreview> {
    return invoke<SemanticEnrolmentPreview>('preview_semantic_enrolment', { request }, signal);
  }

  async confirmSemanticEnrolment(
    request: ConfirmSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('confirm_semantic_enrolment', { request }, signal);
  }

  async planSemanticExclusion(
    request: PlanSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticExclusionPlan> {
    return invoke<SemanticExclusionPlan>('plan_semantic_exclusion', { request }, signal);
  }

  async confirmSemanticExclusion(
    request: ConfirmSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('confirm_semantic_exclusion', { request }, signal);
  }

  async resumeSemanticCleanup(
    request: ResumeSemanticCleanupRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('resume_semantic_cleanup', { request }, signal);
  }

  async pauseSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('pause_semantic_library', { request }, signal);
  }

  async resumeSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('resume_semantic_library', { request }, signal);
  }

  async updateSemanticEligibilityOverrides(
    request: UpdateSemanticEligibilityOverridesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>(
      'update_semantic_eligibility_overrides',
      { request },
      signal,
    );
  }

  async updateSemanticRootWorkspaces(
    request: UpdateSemanticRootWorkspacesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('update_semantic_root_workspaces', { request }, signal);
  }

  async getDiagnostics(signal?: AbortSignal): Promise<DiagnosticsResult> {
    return invoke<DiagnosticsResult>('get_diagnostics', undefined, signal);
  }

  async recordFrontendDiagnostic(error: FrontendDiagnostic, signal?: AbortSignal): Promise<void> {
    return invoke<void>('record_frontend_diagnostic', { error }, signal);
  }

  async getSystemLocations(signal?: AbortSignal): Promise<SystemLocation[]> {
    return invoke<SystemLocation[]>('get_system_locations', undefined, signal);
  }

  async getNetworkHosts(signal?: AbortSignal): Promise<NetworkHosts> {
    return invoke<NetworkHosts>('get_network_hosts', undefined, signal);
  }

  async mountNetworkHost(host: string, signal?: AbortSignal): Promise<void> {
    return invoke<void>('mount_network_host', { host }, signal);
  }

  async getVolumes(signal?: AbortSignal): Promise<Volume[]> {
    return invoke<Volume[]>('get_volumes', undefined, signal);
  }

  async saveSessionCredentials(signal?: AbortSignal): Promise<RuntimeCapabilities> {
    return invoke<RuntimeCapabilities>('save_session_credentials', undefined, signal);
  }

  async getNameIndex(signal?: AbortSignal): Promise<NameIndex> {
    return invoke<NameIndex>('get_name_index', undefined, signal);
  }

  async configureNameIndex(choice: NameIndexChoice, signal?: AbortSignal): Promise<NameIndex> {
    return invoke<NameIndex>('configure_name_index', { request: choice }, signal);
  }

  async ejectVolume(location: Location, signal?: AbortSignal): Promise<void> {
    return invoke<void>('eject_volume', { request: { location } }, signal);
  }

  async getTrash(signal?: AbortSignal): Promise<TrashItem[]> {
    const items = await invoke<TrashItemDto[]>('get_trash', undefined, signal);
    return items.map(trashItemFromDto);
  }

  async restoreTrashItems(ids: readonly string[], signal?: AbortSignal): Promise<void> {
    return invoke<void>('restore_trash_items', { request: { ids } }, signal);
  }

  async purgeTrashItems(
    ids: readonly string[],
    signal?: AbortSignal,
  ): Promise<{ removed: number }> {
    return invoke<{ removed: number }>('purge_trash_items', { request: { ids } }, signal);
  }

  async getHomeDirectory(signal?: AbortSignal): Promise<string | undefined> {
    return (await invoke<string | null>('get_home_directory', undefined, signal)) ?? undefined;
  }

  async expandEnvironmentPath(path: string, signal?: AbortSignal): Promise<string> {
    return invoke<string>('expand_environment_path', { path }, signal);
  }

  startNativeDrag(locations: readonly Location[], signal?: AbortSignal): Promise<void> {
    return invoke<void>('start_native_drag', { locations }, signal);
  }

  writeOsClipboardFiles(locations: readonly Location[], signal?: AbortSignal): Promise<boolean> {
    return invoke<boolean>('write_os_clipboard_files', { locations }, signal);
  }

  readonly watchesClipboard = true;

  readClipboardHistory(
    revision?: number,
    reread = false,
    signal?: AbortSignal,
  ): Promise<ClipboardSnapshot | null> {
    return invoke<ClipboardSnapshot | null>('read_clipboard_history', { revision, reread }, signal);
  }

  clearClipboardHistory(signal?: AbortSignal): Promise<void> {
    return invoke<void>('clear_clipboard_history', undefined, signal);
  }

  readOsClipboardFiles(signal?: AbortSignal): Promise<Location[]> {
    return invoke<Location[]>('read_os_clipboard_files', undefined, signal);
  }

  showPlatformContextMenu(locations: readonly Location[], signal?: AbortSignal): Promise<void> {
    return invoke<void>('show_platform_context_menu', { locations }, signal);
  }

  listOpenWithApplications(
    location: Location,
  ): Promise<import('./file-manager-client').OpenWithApplication[]> {
    return invoke('list_open_with_applications', { location });
  }

  openWithApplication(location: Location, applicationPath: string): Promise<void> {
    return invoke('open_with_application', { location, applicationPath });
  }

  openWithAnyApplication(location: Location): Promise<void> {
    return invoke('open_with_any_application', { location });
  }

  async quit(): Promise<void> {
    await getCurrentWindow().close();
  }

  async openWorkspaceWindow(sourceWorkspaceId?: WorkspaceId): Promise<void> {
    await invoke<void>('open_workspace_window', { sourceWorkspaceId });
  }

  async openViewerWindow(payload: string, title: string): Promise<void> {
    await invoke<void>('open_viewer_window', { payload, title });
  }

  async resyncWorkspace(
    ephemeralWorkspaceId: WorkspaceId,
    targetWorkspaceId?: WorkspaceId,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('resync_workspace', {
        workspaceId: ephemeralWorkspaceId,
        targetWorkspaceId,
      }),
    );
  }

  subscribeLaunches(listener: () => void): Promise<Unsubscribe> {
    return getCurrentWebview().listen('launch-opened', () => listener());
  }

  takeLaunchReveals(workspaceId: WorkspaceId): Promise<readonly LaunchReveal[]> {
    return invoke<LaunchReveal[]>('take_launch_reveals', { workspaceId });
  }

  getShellIntegrations(): Promise<readonly ShellIntegrationStatus[]> {
    return invoke<ShellIntegrationStatus[]>('shell_integrations');
  }

  setShellIntegration(
    integration: ShellIntegration,
    enabled: boolean,
  ): Promise<readonly ShellIntegrationStatus[]> {
    return invoke<ShellIntegrationStatus[]>('set_shell_integration', { integration, enabled });
  }

  subscribeNativeFileDrops(
    listener: (drop: NativeFileDrop) => void,
    onDrag?: (event: NativeDragEvent) => void,
  ): Promise<Unsubscribe> {
    // Listen on the *webview*, not the window: depending on how Tauri created it, a window's
    // webview reports OS drops as a webview event (`emit_to_webview`, only reaching Webview-
    // targeted listeners — the macOS case, task 0062 B1) or as a window event emitted to the
    // shared label, which Webview-targeted listeners also receive.
    return getCurrentWebview().onDragDropEvent(async ({ payload }) => {
      if (payload.type === 'enter' || payload.type === 'over') {
        onDrag?.({ type: 'over', position: payload.position });
        return;
      }
      if (payload.type !== 'drop') {
        onDrag?.({ type: 'leave' });
        return;
      }
      onDrag?.({ type: 'drop' });
      try {
        const locations = await invoke<Location[]>('native_drag_locations', {
          paths: payload.paths,
        });
        listener({ locations, position: payload.position });
      } catch (error) {
        console.error('native file drop could not be resolved', error);
        onDrag?.({ type: 'settled' });
      }
    });
  }

  async getFileIcon(
    sampleLocationUri: string,
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      return new Uint8Array(
        await invoke<number[]>('get_file_icon', { uri: sampleLocationUri }, signal),
      );
    } catch {
      return undefined;
    }
  }

  downloadEntry(location: Location, signal?: AbortSignal): Promise<HydrationOutcomeDto> {
    return invoke<HydrationOutcomeDto>('download_entry', { uri: location.uri }, signal);
  }

  freeLocalSpace(location: Location, signal?: AbortSignal): Promise<void> {
    return invoke<void>('free_local_space', { uri: location.uri }, signal);
  }

  keepDownloaded(location: Location, signal?: AbortSignal): Promise<void> {
    return invoke<void>('keep_downloaded', { uri: location.uri }, signal);
  }

  clearThumbnailCache(signal?: AbortSignal): Promise<void> {
    return invoke<void>('clear_thumbnail_cache', undefined, signal);
  }

  async getThumbnail(
    locationUri: string,
    size: 'small' | 'medium' | 'large',
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      return new Uint8Array(
        await invokeStoppable<number[]>('get_thumbnail', { uri: locationUri, size }, signal),
      );
    } catch {
      return undefined;
    }
  }

  async getImageRendition(
    location: Location,
    options: ImageRenditionOptions,
    signal?: AbortSignal,
  ): Promise<Uint8Array> {
    return new Uint8Array(
      await invokeStoppable<ArrayBuffer>(
        'get_image_rendition',
        { uri: location.uri, maxPx: options.maxPx, format: options.format },
        signal,
      ),
    );
  }

  async getFinderTags(locationUri: string, signal?: AbortSignal): Promise<FinderTags | undefined> {
    try {
      return await invoke<FinderTags>('get_finder_tags', { uri: locationUri }, signal);
    } catch {
      return undefined;
    }
  }

  setFinderTags(locationUri: string, tags: FinderTags, signal?: AbortSignal): Promise<FinderTags> {
    return invoke<FinderTags>('set_finder_tags', { uri: locationUri, request: tags }, signal);
  }

  async getSpotlightComment(
    locationUri: string,
    signal?: AbortSignal,
  ): Promise<SpotlightComment | undefined> {
    try {
      return await invoke<SpotlightComment>('get_spotlight_comment', { uri: locationUri }, signal);
    } catch {
      return undefined;
    }
  }

  setSpotlightComment(
    locationUri: string,
    comment: SpotlightComment,
    signal?: AbortSignal,
  ): Promise<SpotlightComment> {
    return invoke<SpotlightComment>(
      'set_spotlight_comment',
      {
        uri: locationUri,
        request: comment,
      },
      signal,
    );
  }

  manageWatchedFolders(request: OrganizerRequest): Promise<OrganizerResponse> {
    return invoke<OrganizerResponse>('manage_watched_folders', { request });
  }

  estimatePhotoJob(
    root: Location,
    options?: PhotoJobOptions,
    signal?: AbortSignal,
  ): Promise<PhotoEstimate> {
    return invoke<PhotoEstimate>(
      'estimate_photo_job',
      { request: { root, captions: options?.captions ?? false } },
      signal,
    );
  }

  async startPhotoJob(
    root: Location,
    options?: PhotoJobOptions,
    signal?: AbortSignal,
  ): Promise<string> {
    const started = await invoke<{ jobId: string }>(
      'start_photo_job',
      { request: { root, captions: options?.captions ?? false } },
      signal,
    );
    return started.jobId;
  }

  getPhotoJob(jobId: string, signal?: AbortSignal): Promise<PhotoJobProgress> {
    return invoke<PhotoJobProgress>('get_photo_job', { jobId }, signal);
  }

  getPhotoJobFailures(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoFailuresPage> {
    return invoke<PhotoFailuresPage>(
      'get_photo_job_failures',
      { jobId, offset: options?.offset, limit: options?.limit },
      signal,
    );
  }

  async cancelPhotoJob(jobId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_photo_job', { jobId }, signal);
  }

  async getPhotoBriefs(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<readonly PhotoBrief[]> {
    const response = await invoke<{ briefs: PhotoBrief[] }>(
      'get_photo_briefs',
      { request: { locations: [...locations] } },
      signal,
    );
    return response.briefs;
  }

  async getPhotoClusters(
    locations: readonly Location[],
    options: PhotoClusterOptions,
    signal?: AbortSignal,
  ): Promise<PhotoClusters> {
    return invoke<PhotoClusters>(
      'get_photo_clusters',
      { request: { locations: [...locations], ...options } },
      signal,
    );
  }

  async getPhotoRecord(location: Location, signal?: AbortSignal): Promise<PhotoRecord | undefined> {
    const response = await invoke<{ record?: PhotoRecord | null }>(
      'get_photo_record',
      { request: { location } },
      signal,
    );
    return response.record ?? undefined;
  }

  async resetReusedPhotoCaptions(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<number> {
    const response = await invoke<{ reset: number }>(
      'reset_reused_photo_captions',
      { request: { locations } },
      signal,
    );
    return response.reset;
  }

  listPhotosBySource(
    filter: PhotoSourceFilter,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoSourcePage> {
    return invoke<PhotoSourcePage>(
      'list_photos_by_source',
      {
        request: {
          filter: sourceFilterBody(filter),
          offset: options?.offset ?? 0,
          ...(options?.limit ? { limit: options.limit } : {}),
        },
      },
      signal,
    );
  }

  selectPhotosBySource(
    filter: PhotoSourceFilter,
    signal?: AbortSignal,
  ): Promise<PhotoSourceSelection> {
    return invoke<PhotoSourceSelection>(
      'select_photos_by_source',
      { request: { filter: sourceFilterBody(filter) } },
      signal,
    );
  }

  async markPhotosMine(
    locations: readonly Location[],
    mine: boolean,
    signal?: AbortSignal,
  ): Promise<number> {
    const response = await invoke<{ changed: number }>(
      'mark_photos_mine',
      { request: { locations, mine } },
      signal,
    );
    return response.changed;
  }

  getPhotoOrphans(
    root: Location,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoOrphansPage> {
    return invoke<PhotoOrphansPage>(
      'get_photo_orphans',
      { request: { root, offset: options?.offset ?? 0, limit: options?.limit } },
      signal,
    );
  }

  previewPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<PhotoWriteBackPreview> {
    return invoke<PhotoWriteBackPreview>(
      'preview_photo_write_back',
      { request: { photos, options } },
      signal,
    );
  }

  async startPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<StartPhotoWriteBackResult> {
    const data = await invoke<StartPhotoWriteBackResponseDto>(
      'start_photo_write_back',
      { request: { photos, options } },
      signal,
    );
    return {
      ...(data.operation == null ? {} : { operation: operationFromDto(data.operation) }),
      leftOut: data.leftOut,
    };
  }

  getOperationCompanions(
    type: OperationKind,
    sources: readonly Location[],
    signal?: AbortSignal,
  ): Promise<OperationCompanions> {
    return invoke<OperationCompanions>(
      'get_operation_companions',
      { request: { operationType: type, sources: [...sources] } },
      signal,
    );
  }

  excludePhotoFolder(location: Location, signal?: AbortSignal): Promise<PhotoExclusionResult> {
    return invoke<PhotoExclusionResult>('exclude_photo_folder', { request: { location } }, signal);
  }

  async searchPhotos(query: string, limit?: number, signal?: AbortSignal): Promise<PhotoHit[]> {
    const response = await invoke<{ hits: { location: Location; score: number }[] }>(
      'search_photos',
      { request: { query, limit } },
      signal,
    );
    return response.hits.map(photoHitFromDto);
  }

  getFacesComponent(signal?: AbortSignal): Promise<FacesComponentStatus> {
    return invoke<FacesComponentStatus>('get_faces_component', undefined, signal);
  }

  enableFaces(request: EnableFacesRequest, signal?: AbortSignal): Promise<FacesComponentStatus> {
    return invoke<FacesComponentStatus>('enable_faces', { request }, signal);
  }

  installFaces(signal?: AbortSignal): Promise<FacesComponentStatus> {
    return invoke<FacesComponentStatus>('install_faces', undefined, signal);
  }

  removeFacesComponent(signal?: AbortSignal): Promise<RemoveFacesResult> {
    return invoke<RemoveFacesResult>('remove_faces_component', undefined, signal);
  }

  listFaceClusters(
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<FaceClusterPage> {
    return invoke<FaceClusterPage>(
      'list_face_clusters',
      { request: { offset: options?.offset ?? 0, limit: options?.limit } },
      signal,
    );
  }

  async nameFaceCluster(
    clusterId: number,
    name: string | undefined,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke('name_face_cluster', { request: { clusterId, name } }, signal);
  }

  async mergeFaceClusters(
    targetId: number,
    sourceIds: readonly number[],
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke('merge_face_clusters', { request: { targetId, sourceIds } }, signal);
  }

  async splitFaceCluster(
    clusterId: number,
    faceIds: readonly string[],
    signal?: AbortSignal,
  ): Promise<number> {
    const response = await invoke<{ clusterId: number }>(
      'split_face_cluster',
      { request: { clusterId, faceIds } },
      signal,
    );
    return response.clusterId;
  }

  rejectFaces(
    target: { faceIds?: readonly string[]; clusterId?: number },
    signal?: AbortSignal,
  ): Promise<RejectFacesResult> {
    return invoke<RejectFacesResult>(
      'reject_faces',
      { request: { faceIds: target.faceIds ?? [], clusterId: target.clusterId } },
      signal,
    );
  }

  getFaceDetail(faceId: string, signal?: AbortSignal): Promise<FaceDetail> {
    return invoke<FaceDetail>('get_face_detail', { faceId }, signal);
  }

  async getFaceCrop(
    faceId: string,
    edge?: number,
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      return new Uint8Array(await invoke<number[]>('get_face_crop', { faceId, edge }, signal));
    } catch {
      return undefined;
    }
  }

  async searchPhotosOfPerson(
    query: string,
    limit?: number,
    signal?: AbortSignal,
  ): Promise<PhotoHit[]> {
    const response = await invoke<{ hits: { location: Location; score: number }[] }>(
      'search_photos_of_person',
      { request: { query, limit } },
      signal,
    );
    return response.hits.map(photoHitFromDto);
  }

  getVaultStatus(signal?: AbortSignal): Promise<VaultStatus> {
    return invoke<VaultStatus>('get_vault_status', undefined, signal);
  }

  getEncryptedFolders(): Promise<EncryptedFolders> {
    return invoke<EncryptedFolders>('get_encrypted_folders');
  }

  unlockEncryptedFolder(
    folder: Location,
    passphrase: string | undefined,
    remember: boolean,
  ): Promise<EncryptedFolder> {
    return invoke<EncryptedFolder>('unlock_encrypted_folder', {
      request: { folder, passphrase, remember },
    });
  }

  inspectEncryptedFolder(folder: Location): Promise<EncryptedFolderInspection> {
    return invoke<EncryptedFolderInspection>('inspect_encrypted_folder', { request: { folder } });
  }

  createEncryptedFolder(folder: Location, passphrase: string, remember: boolean, name?: string) {
    return invoke<{ location: Location; recoveryKey: string }>('create_encrypted_folder', {
      request: { folder, passphrase, remember, name },
    });
  }

  async changeEncryptedFolderPassphrase(
    folder: Location,
    proof: EncryptedFolderProof,
    next: string,
  ): Promise<void> {
    await invoke('change_encrypted_folder_passphrase', { request: { folder, ...proof, next } });
  }

  lockEncryptedFolder(location: Location): Promise<EncryptedFolders> {
    return invoke<EncryptedFolders>('lock_encrypted_folder', { request: { location } });
  }

  setEncryptedFolderIdleMinutes(idleMinutes: number): Promise<EncryptedFolders> {
    return invoke<EncryptedFolders>('set_encrypted_folder_settings', { request: { idleMinutes } });
  }

  listRules(): Promise<AutomationRule[]> {
    return invoke<AutomationRule[]>('list_rules');
  }

  saveRule(rule: AutomationRule): Promise<AutomationRule> {
    return invoke<AutomationRule>('save_rule', { rule });
  }

  deleteRule(ruleId: string): Promise<void> {
    return invoke<void>('delete_rule', { ruleId });
  }

  importRules(document: string): Promise<AutomationRule[]> {
    return invoke<AutomationRule[]>('import_rules', { request: { document } });
  }

  dryRunRule(rule: AutomationRule): Promise<RuleDryRun> {
    return invoke<RuleDryRun>('dry_run_rule', { rule });
  }

  ruleActivity(): Promise<RuleActivity[]> {
    return invoke<RuleActivity[]>('rule_activity');
  }

  listRecipes(): Promise<Recipe[]> {
    return invoke<Recipe[]>('list_recipes');
  }

  saveRecipe(recipe: Recipe): Promise<Recipe> {
    return invoke<Recipe>('save_recipe', { recipe });
  }

  deleteRecipe(recipeId: string): Promise<void> {
    return invoke<void>('delete_recipe', { recipeId });
  }

  importRecipes(document: string): Promise<Recipe[]> {
    return invoke<Recipe[]>('import_recipes', { request: { document } });
  }

  previewRecipe(request: RecipeRequest): Promise<RecipePreview> {
    return invoke<RecipePreview>('preview_recipe', { request });
  }

  runRecipe(request: RecipeRequest): Promise<RecipeRun> {
    return invoke<RecipeRun>('run_recipe', { request });
  }

  getRecipeRun(runId: string): Promise<RecipeRun> {
    return invoke<RecipeRun>('get_recipe_run', { runId });
  }

  cancelRecipeRun(runId: string): Promise<void> {
    return invoke<void>('cancel_recipe_run', { runId });
  }

  readAudioTags(locations: readonly Location[]): Promise<AudioTags[]> {
    return invoke<AudioTags[]>('read_audio_tags', { request: { locations } });
  }

  extractAudioCover(location: Location): Promise<Location> {
    return invoke<Location>('extract_audio_cover', { request: { location } });
  }

  exportSettings(sections: readonly SettingsSection[], folder: Location): Promise<Location> {
    return invoke<Location>('export_settings', { request: { sections, folder } });
  }

  previewSettingsImport(file: Location): Promise<SettingsSectionPreview[]> {
    return invoke<SettingsSectionPreview[]>('preview_settings_import', { request: { file } });
  }

  importSettings(file: Location, choices: readonly SettingsImportChoice[]): Promise<void> {
    return invoke<void>('import_settings', { request: { file, choices } });
  }

  listSettingsBackups(): Promise<SettingsBackup[]> {
    return invoke<SettingsBackup[]>('list_settings_backups');
  }

  restoreSettingsBackup(id: string): Promise<void> {
    return invoke<void>('restore_settings_backup', { request: { id } });
  }

  startLanShare(
    sources: readonly Location[],
    minutes: number,
    receive?: LanReceive,
  ): Promise<LanShare> {
    return invoke<LanShare>('start_lan_share', { sources, minutes, receive });
  }

  createSharedLink(): Promise<never> {
    return Promise.reject(new Error('This needs a Procyon server.'));
  }

  listSharedLinks(): Promise<never> {
    return Promise.reject(new Error('This needs a Procyon server.'));
  }

  revokeSharedLink(): Promise<never> {
    return Promise.reject(new Error('This needs a Procyon server.'));
  }

  shareWithSystem(sources: readonly Location[]): Promise<void> {
    return invoke<void>('share_with_system', { sources });
  }

  listLanShares(): Promise<LanShare[]> {
    return invoke<LanShare[]>('list_lan_shares');
  }

  stopLanShare(id: string): Promise<void> {
    return invoke<void>('stop_lan_share', { id });
  }

  lanStatus(): Promise<LanStatus> {
    return invoke<LanStatus>('get_lan_status');
  }

  configureLan(enabled: boolean, deviceName: string): Promise<void> {
    return invoke<void>('configure_lan', { request: { enabled, deviceName } });
  }

  openLanPairing(): Promise<string> {
    return invoke<string>('open_lan_pairing');
  }

  closeLanPairing(): Promise<void> {
    return invoke<void>('close_lan_pairing');
  }

  pairLanDevice(device: string, code: string): Promise<void> {
    return invoke<void>('pair_lan_device', { request: { device, code } });
  }

  updateLanPeer(device: string, name: string, autoAcceptFolder?: Location): Promise<void> {
    return invoke<void>('update_lan_peer', { request: { device, name, autoAcceptFolder } });
  }

  removeLanPeer(device: string): Promise<void> {
    return invoke<void>('remove_lan_peer', { request: { device } });
  }

  sendToLanDevice(device: string, sources: readonly Location[]): Promise<Operation> {
    return invoke<Operation>('send_to_lan_device', { request: { device, sources } });
  }

  acceptLanOffer(offer: string, folder: Location, policy: LanConflictPolicy): Promise<Operation> {
    return invoke<Operation>('accept_lan_offer', { request: { offer, folder, policy } });
  }

  declineLanOffer(offer: string): Promise<void> {
    return invoke<void>('decline_lan_offer', { request: { offer } });
  }

  createVault(path: string, password: string): Promise<VaultStatus> {
    return invoke<VaultStatus>('create_vault', { request: { path, password } });
  }

  unlockVault(path: string, password: string): Promise<VaultStatus> {
    return invoke<VaultStatus>('unlock_vault', { request: { path, password } });
  }

  async probeVaultFile(path: string): Promise<boolean> {
    const found = await invoke<{ exists: boolean }>('probe_vault_file', { request: { path } });
    return found.exists;
  }

  async changeVaultPassword(currentPassword: string, newPassword: string): Promise<void> {
    await invoke<void>('change_vault_password', { request: { currentPassword, newPassword } });
  }

  unlockVaultWithKeychain(path: string): Promise<VaultStatus> {
    return invoke<VaultStatus>('unlock_vault_with_keychain', { request: { path } });
  }

  setVaultKeychain(enabled: boolean): Promise<VaultStatus> {
    return invoke<VaultStatus>('set_vault_keychain', { request: { enabled } });
  }

  previewVaultImport(content: string): Promise<VaultImportPreview> {
    return invoke<VaultImportPreview>('preview_vault_import', {
      request: { content },
    });
  }

  async importIntoVault(content: string): Promise<number> {
    const result = await invoke<{ added: number }>('import_into_vault', {
      request: { content },
    });
    return result.added;
  }

  lockVault(): Promise<VaultStatus> {
    return invoke<VaultStatus>('lock_vault');
  }

  setVaultIdleMinutes(idleMinutes: number): Promise<VaultStatus> {
    return invoke<VaultStatus>('set_vault_settings', { request: { idleMinutes } });
  }

  reloadVault(): Promise<void> {
    return invoke<void>('reload_vault');
  }

  async searchVaultItems(query: string, signal?: AbortSignal): Promise<VaultItemSummary[]> {
    const list = await invoke<{ items: VaultItemSummary[] }>(
      'search_vault_items',
      { request: { query } },
      signal,
    );
    return list.items;
  }

  getVaultItem(id: string, signal?: AbortSignal): Promise<VaultItem> {
    return invoke<VaultItem>('get_vault_item', { request: { id } }, signal);
  }

  saveVaultItem(draft: VaultItemDraft): Promise<VaultItem> {
    return invoke<VaultItem>('save_vault_item', { request: draft });
  }

  deleteVaultItem(id: string): Promise<void> {
    return invoke<void>('delete_vault_item', { request: { id } });
  }

  async revealVaultSecret(id: string, target: VaultSecretTarget): Promise<string> {
    const secret = await invoke<{ value: string }>('reveal_vault_secret', {
      request: { id, target },
    });
    return secret.value;
  }

  setVaultRecoveryCodeUsed(id: string, index: number, used: boolean): Promise<VaultItem> {
    return invoke<VaultItem>('set_vault_recovery_code_used', { request: { id, index, used } });
  }

  getVaultTotpCode(id: string): Promise<VaultTotpCode> {
    return invoke<VaultTotpCode>('get_vault_totp_code', { request: { id } });
  }

  async generateVaultPassword(options: VaultPasswordOptions): Promise<string> {
    const secret = await invoke<{ value: string }>('generate_vault_password', { options });
    return secret.value;
  }

  copyVaultSecret(value: string): Promise<void> {
    return invoke<void>('set_clipboard_text', { text: value });
  }

  clearVaultSecret(value: string): Promise<void> {
    return invoke<void>('clear_clipboard_text', { expected: value });
  }

  getNotesSetup(signal?: AbortSignal): Promise<NotesSetup> {
    return invoke<NotesSetup>('get_notes_setup', undefined, signal);
  }

  setNotesRoot(location: Location, signal?: AbortSignal): Promise<NotesSetup> {
    return invoke<NotesSetup>('set_notes_root', { request: { location } }, signal);
  }

  searchNotes(request: SearchNotesRequest, signal?: AbortSignal): Promise<NotesSearchResult> {
    return invoke<NotesSearchResult>('search_notes', { request }, signal);
  }

  readNote(path: string, signal?: AbortSignal): Promise<Note> {
    return invoke<Note>('read_note', { request: { path } }, signal);
  }

  draftNote(request: DraftNoteRequest, signal?: AbortSignal): Promise<NoteDraft> {
    return invoke<NoteDraft>('draft_note', { request }, signal);
  }

  getNotesPreferences(signal?: AbortSignal): Promise<NotesPreferences> {
    return invoke<NotesPreferences>('get_notes_preferences', undefined, signal);
  }

  setNotesPreferences(
    preferences: NotesPreferences,
    signal?: AbortSignal,
  ): Promise<NotesPreferences> {
    return invoke<NotesPreferences>('set_notes_preferences', { request: preferences }, signal);
  }

  getNoteBacklinks(location: Location, signal?: AbortSignal): Promise<NoteBacklinks> {
    return invoke<NoteBacklinks>('get_note_backlinks', { request: { location } }, signal);
  }

  previewNoteRename(
    from: Location,
    to: Location,
    signal?: AbortSignal,
  ): Promise<NoteRenamePreview> {
    return invoke<NoteRenamePreview>('preview_note_rename', { request: { from, to } }, signal);
  }

  async renameNote(
    from: Location,
    to: Location,
    token: string,
    signal?: AbortSignal,
  ): Promise<Operation> {
    return operationFromDto(
      await invoke<OperationDto>('rename_note', { request: { from, to, token } }, signal),
    );
  }

  listNotes(signal?: AbortSignal): Promise<NoteList> {
    return invoke<NoteList>('list_notes', undefined, signal);
  }

  openDailyNote(date: string, signal?: AbortSignal): Promise<NoteTarget> {
    return invoke<NoteTarget>('open_daily_note', { request: { date } }, signal);
  }

  captureNote(text: string, date: string, signal?: AbortSignal): Promise<NoteTarget> {
    return invoke<NoteTarget>('capture_note', { request: { text, date } }, signal);
  }

  saveNoteAttachment(
    note: Location,
    dataBase64: string,
    signal?: AbortSignal,
  ): Promise<NoteAttachment> {
    return invoke<NoteAttachment>(
      'save_note_attachment',
      { request: { note, dataBase64 } },
      signal,
    );
  }

  async openQuickCapture(): Promise<boolean> {
    await invoke<void>('open_quick_capture');
    return true;
  }

  closeQuickCapture(): Promise<void> {
    return invoke<void>('close_quick_capture');
  }

  async listFileTemplates(signal?: AbortSignal): Promise<FileTemplateEntry[]> {
    return invoke<FileTemplateEntry[]>('list_file_templates', undefined, signal);
  }

  async getSettings(signal?: AbortSignal): Promise<Settings> {
    return settingsFromDto(await invoke<SettingsDto>('get_settings', undefined, signal));
  }

  async updateSettings(settings: Settings, signal?: AbortSignal): Promise<Settings> {
    return settingsFromDto(
      await invoke<SettingsDto>('update_settings', { settings: settingsToDto(settings) }, signal),
    );
  }

  async getAppVersion(signal?: AbortSignal): Promise<string> {
    signal?.throwIfAborted();
    return getVersion();
  }

  async checkForAppUpdate(
    signal?: AbortSignal,
    options: AppUpdateCheckOptions = {},
  ): Promise<AppUpdateCheck> {
    signal?.throwIfAborted();
    const includeBeta = options.includeBeta === true;
    const update = await invoke<AppUpdateMetadata | null>('check_app_update', { includeBeta });
    signal?.throwIfAborted();
    if (update === null) {
      const [currentVersion, latestVersion] = await Promise.all([
        getVersion(),
        invoke<string>('get_app_update_channel_version', { includeBeta }),
      ]);
      signal?.throwIfAborted();
      return { currentVersion, latestVersion };
    }
    return {
      currentVersion: update.currentVersion,
      latestVersion: update.version,
      update: {
        currentVersion: update.currentVersion,
        version: update.version,
        ...(update.body === null ? {} : { body: update.body }),
      },
    };
  }

  async removeApplicationData(): Promise<void> {
    await invoke('remove_application_data');
  }

  async installAppUpdate(
    onProgress?: (progress: AppUpdateProgress) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    signal?.throwIfAborted();
    const onEvent = new Channel<AppUpdateDownloadEvent>((event) => {
      if (event.event === 'Started') {
        onProgress?.({
          event: 'started',
          ...(event.data.contentLength == null ? {} : { contentLength: event.data.contentLength }),
        });
      } else if (event.event === 'Progress') {
        onProgress?.({ event: 'progress', chunkLength: event.data.chunkLength });
      } else {
        onProgress?.({ event: 'finished' });
      }
    });
    await invoke('install_app_update', { onEvent });
    await invoke('relaunch_app');
  }

  listWorkspaces(signal?: AbortSignal): Promise<WorkspaceSummary[]> {
    return invoke<WorkspaceSummary[]>('list_workspaces', undefined, signal);
  }

  async startWorkspace(
    workspaceId?: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('start_workspace', { workspaceId }, signal),
      { redirectSessionOnlyTabs: true },
    );
  }

  async createWorkspace(
    request: CreateWorkspaceRequest,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('create_workspace', { request }, signal),
    );
  }

  async getWorkspace(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('get_workspace', { workspaceId }, signal),
      {
        redirectSessionOnlyTabs: true,
      },
    );
  }

  renameWorkspace(
    workspaceId: WorkspaceId,
    name: string,
    expectedRevision: number,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return this.dispatchWorkspaceCommand(
      { type: 'renameWorkspace', workspaceId, name, expectedRevision },
      signal,
    );
  }

  async deleteWorkspace(
    workspaceId: WorkspaceId,
    expectedRevision?: number,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke('delete_workspace', { workspaceId, expectedRevision }, signal);
  }

  async openWorkspace(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('open_workspace', { workspaceId }, signal),
      {
        redirectSessionOnlyTabs: true,
      },
    );
  }

  async dispatchWorkspaceCommand(
    command: WorkspaceCommand,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('apply_workspace_command', { command }, signal),
    );
  }

  async navigatePane(request: NavigateRequest, signal?: AbortSignal): Promise<DirectorySnapshot> {
    return directorySnapshotFromDto(
      await invoke<DirectorySnapshotDto>('navigate_pane', { request }, signal),
    );
  }

  async listDirectory(
    request: ListDirectoryRequest,
    signal?: AbortSignal,
  ): Promise<DirectorySnapshot> {
    const started = perfStart();
    const dto = await invoke<DirectorySnapshotDto>('list_directory', { request }, signal);
    const invoked = perfStart();
    perfEnd('invoke-list_directory', started, { entries: dto.entries.length });
    const snapshot = directorySnapshotFromDto(dto);
    perfEnd('map-snapshot', invoked, { entries: dto.entries.length });
    return snapshot;
  }

  async listDirectoryChildren(
    location: Location,
    showHidden: boolean,
    signal?: AbortSignal,
  ): Promise<readonly EntrySummary[]> {
    const children = await invoke<EntrySummaryDto[]>(
      'list_directory_children',
      {
        request: { location, showHidden },
      },
      signal,
    );
    return children.map(entrySummaryFromDto);
  }

  async getEntryMetadata(
    request: EntryMetadataRequest,
    signal?: AbortSignal,
  ): Promise<EntryMetadata> {
    return entryMetadataFromDto(
      await invoke<EntryMetadataDto>('get_entry_metadata', { request }, signal),
    );
  }

  async setDirectoryWatches(
    request: SetDirectoryWatchesRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke<void>('set_directory_watches', { request }, signal);
  }

  async setPaneActivity(request: SetPaneActivityRequest, signal?: AbortSignal): Promise<void> {
    await invoke<void>('set_pane_activity', { request }, signal);
  }

  readFileRange(request: ReadFileRangeRequest, signal?: AbortSignal): Promise<FileRangeChunk> {
    return invoke<FileRangeChunk>('read_file_range', { request }, signal);
  }

  async previewGeoConversion(
    locations: readonly Location[],
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<GeoConversionReport[]> {
    const response = await invoke<{ reports: GeoConversionReport[] }>(
      'preview_geo_conversion',
      {
        request: { locations, targetFormat: format, csvWkt },
      },
      signal,
    );
    return response.reports;
  }

  previewGeoMinify(
    location: Location,
    minify: GeoMinify,
    signal?: AbortSignal,
  ): Promise<GeoMinifyPreview> {
    return invoke<GeoMinifyPreview>(
      'preview_geo_minify',
      { request: { location, minify } },
      signal,
    );
  }

  convertGeoText(
    text: string,
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<{ content: string; extension: string; notes: GeoMessage[] }> {
    return invoke('convert_geo_text', { request: { text, targetFormat: format, csvWkt } }, signal);
  }

  parseGeoText(text: string, signal?: AbortSignal): Promise<GeoDocument> {
    return invoke<GeoDocument>('parse_geo_text', { request: { text } }, signal);
  }

  geocodePlaces(query: string, signal?: AbortSignal): Promise<GeocodeResponse> {
    return invoke<GeocodeResponse>('geocode_places', { request: { query } }, signal);
  }

  readGeoFile(
    location: Location,
    signal?: AbortSignal,
    options?: GeoReadOptions,
  ): Promise<GeoDocument> {
    return invoke<GeoDocument>(
      'read_geo_file',
      {
        request: { location, ...options },
      },
      signal,
    );
  }

  async readImageGps(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<ImageGpsEntry[]> {
    const response = await invoke<{ entries: ImageGpsEntry[] }>(
      'read_image_gps',
      {
        request: { locations },
      },
      signal,
    );
    return response.entries;
  }

  async readImageSummaries(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<ImageSummary[]> {
    const response = await invoke<{ entries: ImageSummary[] }>(
      'read_image_summaries',
      {
        request: { locations },
      },
      signal,
    );
    return response.entries;
  }

  async readPhotoCulling(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<PhotoCulling[]> {
    const response = await invoke<{ items: PhotoCulling[] }>(
      'read_photo_culling',
      { request: { locations } },
      signal,
    );
    return response.items;
  }

  inspectAttributes(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectAttributesResult> {
    return invoke<InspectAttributesResult>(
      'inspect_attributes',
      {
        request: { sources: locations },
      },
      signal,
    );
  }

  async diffRows(
    windowId: string,
    start: number,
    count: number,
    signal?: AbortSignal,
  ): Promise<readonly DiffRow[]> {
    const response = await invoke<{ rows: DiffRow[] }>(
      'diff_rows',
      { request: { windowId, start, count } },
      signal,
    );
    return response.rows;
  }

  closeDiff(windowId: string): Promise<void> {
    return invoke<void>('close_diff', { request: { windowId } });
  }

  diffFiles(
    left: Location,
    right: Location,
    options?: FileDiffOptions,
    signal?: AbortSignal,
  ): Promise<FileDiffResult> {
    return invoke<FileDiffResult>(
      'diff_files',
      {
        request: {
          left,
          right,
          ignoreWhitespace: options?.ignoreWhitespace ?? false,
          ignoreCase: options?.ignoreCase ?? false,
          ...(options?.fromOffset === undefined ? {} : { fromOffset: options.fromOffset }),
        },
      },
      signal,
    );
  }

  inspectSplitSet(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectSplitSetResult> {
    return invoke<InspectSplitSetResult>(
      'inspect_split_set',
      {
        request: { locations },
      },
      signal,
    );
  }

  previewAttributeChange(
    locations: readonly Location[],
    recursive: boolean,
    scope: AttributeScope,
    signal?: AbortSignal,
  ): Promise<AttributeChangePreview> {
    return invoke<AttributeChangePreview>(
      'preview_attribute_change',
      {
        request: { sources: locations, recursive, scope },
      },
      signal,
    );
  }

  readImageMetadata(location: Location, signal?: AbortSignal): Promise<ImageMetadata> {
    return invoke<ImageMetadata>('read_image_metadata', { request: { location } }, signal);
  }

  resolveMetadataTokens(
    request: ResolveMetadataTokensRequest,
    signal?: AbortSignal,
  ): Promise<ResolveMetadataTokensResult> {
    return invoke<ResolveMetadataTokensResult>('resolve_metadata_tokens', { request }, signal);
  }

  mapTileUrlTemplate(): Promise<string> {
    // Served by the desktop host's `procyon-tiles` URI scheme (task 0275). `convertFileSrc`
    // encodes its argument, so a one-letter probe is replaced by the placeholders afterwards.
    const probe = convertFileSrc('x', 'procyon-tiles');
    return Promise.resolve(`${probe.slice(0, -1)}{z}/{x}/{y}`);
  }

  downloadUrl(_location: Location): Promise<string> {
    return Promise.reject(desktopHostRequiredError());
  }

  downloadZipUrl(_locations: readonly Location[]): Promise<string> {
    return Promise.reject(desktopHostRequiredError());
  }

  uploadFile(_directory: Location, _file: File, _options?: UploadFileOptions): Promise<Operation> {
    return Promise.reject(desktopHostRequiredError());
  }

  mediaUrl(location: Location, _signal?: AbortSignal): Promise<string> {
    // Served by the desktop host's `procyon-media` URI scheme (task 0260).
    return Promise.resolve(
      convertFileSrc(
        JSON.stringify({ providerId: location.providerId, uri: location.uri }),
        'procyon-media',
      ),
    );
  }

  describeVideo(location: Location, signal?: AbortSignal): Promise<VideoDescription> {
    return invoke<VideoDescription>('describe_video', { request: { location } }, signal);
  }

  async readVideoSubtitle(
    request: ReadVideoSubtitleRequest,
    signal?: AbortSignal,
  ): Promise<string> {
    const document = await invoke<{ vtt: string }>('read_video_subtitle', { request }, signal);
    return document.vtt;
  }

  async readVideoSegment(
    location: Location,
    segment: VideoSegment,
    signal?: AbortSignal,
  ): Promise<ArrayBuffer> {
    const url = await this.mediaUrl(location);
    return fetchVideoSegment(`${url}?${videoSegmentQuery(segment).toString()}`, signal);
  }

  openDocxPreview(request: OpenDocxPreviewRequest, signal?: AbortSignal): Promise<DocxPreview> {
    return invoke<DocxPreview>('open_docx_preview', { request }, signal);
  }

  readDocxPreviewResource(
    request: ReadDocxPreviewResourceRequest,
    signal?: AbortSignal,
  ): Promise<DocxPreviewResource> {
    return invoke<DocxPreviewResource>('read_docx_preview_resource', { request }, signal);
  }

  closeDocxPreview(request: DocxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('close_docx_preview', { request }, signal);
  }

  openPptxPreview(request: OpenPptxPreviewRequest, signal?: AbortSignal): Promise<PptxPreview> {
    return invoke<PptxPreview>('open_pptx_preview', { request }, signal);
  }

  readPptxPreviewPdf(
    request: ReadPptxPreviewPdfRequest,
    signal?: AbortSignal,
  ): Promise<FileRangeChunk> {
    return invoke<FileRangeChunk>('read_pptx_preview_pdf', { request }, signal);
  }

  closePptxPreview(request: PptxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('close_pptx_preview', { request }, signal);
  }

  openStructuredView(
    request: OpenStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    return invoke<StructuredView>('open_structured_view', { request }, signal);
  }

  getStructuredViewStatus(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<StructuredViewStatus> {
    return invoke<StructuredViewStatus>('structured_view_status', { request }, signal);
  }

  updateStructuredView(
    request: UpdateStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    return invoke<StructuredView>('update_structured_view', { request }, signal);
  }

  readStructuredRows(
    request: ReadStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRows> {
    return invoke<StructuredRows>('read_structured_rows', { request }, signal);
  }

  readStructuredJsonWindow(
    request: ReadStructuredJsonWindowRequest,
    signal?: AbortSignal,
  ): Promise<StructuredJsonWindow> {
    return invoke<StructuredJsonWindow>('read_structured_json_window', { request }, signal);
  }

  searchStructuredRows(
    request: SearchStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRowSearch> {
    return invoke<StructuredRowSearch>('search_structured_rows', { request }, signal);
  }

  async closeStructuredView(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke<void>('close_structured_view', { request }, signal);
  }

  openSqliteView(request: OpenSqliteViewRequest, signal?: AbortSignal): Promise<SqliteView> {
    return invoke<SqliteView>('open_sqlite_view', { request }, signal);
  }

  querySqliteView(
    request: QuerySqliteViewRequest,
    signal?: AbortSignal,
  ): Promise<SqliteQueryResult> {
    return invoke<SqliteQueryResult>('query_sqlite_view', { request }, signal);
  }

  async closeSqliteView(request: SqliteViewSessionRequest, signal?: AbortSignal): Promise<void> {
    await invoke<void>('close_sqlite_view', { request }, signal);
  }

  loadEditableFile(request: LoadEditableFileRequest, signal?: AbortSignal): Promise<EditableFile> {
    return invoke<EditableFile>('load_editable_file', { request }, signal);
  }

  async calculate(expression: string, signal?: AbortSignal): Promise<string> {
    const { result } = await invoke<{ result: string }>(
      'calculate',
      { request: { expression } },
      signal,
    );
    return result;
  }

  createFavicon(request: CreateFaviconRequest, signal?: AbortSignal): Promise<CreateFaviconResult> {
    return invoke<CreateFaviconResult>('create_favicon', { request }, signal);
  }

  createFileWithContent(
    location: Location,
    dataBase64: string,
    signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('create_file_with_content', { request: { location, dataBase64 } }, signal);
  }

  saveEditableFile(
    request: SaveEditableFileRequest,
    signal?: AbortSignal,
  ): Promise<EditableFileSave> {
    return invoke<EditableFileSave>('save_editable_file', { request }, signal);
  }

  searchInFile(request: SearchInFileRequest, signal?: AbortSignal): Promise<SearchInFileResult> {
    return invoke<SearchInFileResult>('search_in_file', { request }, signal);
  }

  calculateFolderSize(
    request: CalculateFolderSizeRequest,
    signal?: AbortSignal,
  ): Promise<CalculateFolderSizeResult> {
    return invoke<CalculateFolderSizeResult>('calculate_folder_size', { request }, signal);
  }

  validateRenameBatch(
    request: ValidateRenameBatchRequest,
    signal?: AbortSignal,
  ): Promise<ValidateRenameBatchResult> {
    return invoke<ValidateRenameBatchResult>('validate_rename_batch', { request }, signal);
  }

  createShareLink(request: CreateShareLinkRequest, signal?: AbortSignal): Promise<ShareLink> {
    return invoke<ShareLink>('create_share_link', { request }, signal);
  }

  async restorePreviousVersion(target: PreviousVersionTarget, signal?: AbortSignal): Promise<void> {
    await invoke('restore_previous_version', { request: target }, signal);
  }

  async openPreviousVersion(
    target: PreviousVersionTarget,
    signal?: AbortSignal,
  ): Promise<EntrySummary> {
    return entrySummaryFromDto(
      await invoke<EntrySummaryDto>('open_previous_version', { request: target }, signal),
    );
  }

  savePreviousVersionCopy(
    target: PreviousVersionTarget,
    signal?: AbortSignal,
  ): Promise<SavedVersionCopy> {
    return invoke<SavedVersionCopy>('save_previous_version_copy', { request: target }, signal);
  }

  previousVersions(
    request: PreviousVersionsRequest,
    signal?: AbortSignal,
  ): Promise<PreviousVersionsResult> {
    return invoke<PreviousVersionsResult>('previous_versions', { request }, signal);
  }

  archiveSummary(
    request: ArchiveSummaryRequest,
    signal?: AbortSignal,
  ): Promise<ArchiveSummaryResult> {
    return invoke<ArchiveSummaryResult>('archive_summary', { request }, signal);
  }

  scanDiskUsage(request: ScanDiskUsageRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('scan_disk_usage', { request }, signal);
  }

  async cancelDiskUsage(scanId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_disk_usage', { scanId }, signal);
  }

  async saveDiskUsageScan(
    request: SaveDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<SavedDiskUsageScan> {
    return invoke<SavedDiskUsageScan>('save_disk_usage_scan', { request }, signal);
  }

  async listSavedDiskUsageScans(
    request: ListSavedDiskUsageScansRequest,
    signal?: AbortSignal,
  ): Promise<ListSavedDiskUsageScansResult> {
    return invoke<ListSavedDiskUsageScansResult>(
      'list_saved_disk_usage_scans',
      { request },
      signal,
    );
  }

  async deleteSavedDiskUsageScan(
    request: DeleteSavedDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke('delete_saved_disk_usage_scan', { request }, signal);
  }

  async compareDiskUsageScan(
    request: CompareDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<DiskUsageComparison> {
    return invoke<DiskUsageComparison>('compare_disk_usage_scan', { request }, signal);
  }

  discoverApplicationUninstallCandidates(
    request: DiscoverApplicationUninstallCandidatesRequest,
    signal?: AbortSignal,
  ): Promise<DiscoverApplicationUninstallCandidatesResult> {
    return invoke<DiscoverApplicationUninstallCandidatesResult>(
      'discover_application_uninstall_candidates',
      { request },
      signal,
    );
  }

  removeApplicationDockIcon(
    request: RemoveApplicationDockIconRequest,
    signal?: AbortSignal,
  ): Promise<RemoveApplicationDockIconResult> {
    return invoke<RemoveApplicationDockIconResult>(
      'remove_application_dock_icon',
      { request },
      signal,
    );
  }

  gitFileHistory(
    request: GitFileHistoryRequest,
    signal?: AbortSignal,
  ): Promise<GitFileHistoryResult> {
    return invoke<GitFileHistoryResult>('get_file_git_history', { request }, signal);
  }

  gitRepository(request: GitRepositoryRequest, signal?: AbortSignal): Promise<GitRepositoryResult> {
    return invoke<GitRepositoryResult>('get_git_repository', { request }, signal);
  }

  fileTags(request: FileTagsRequest, signal?: AbortSignal): Promise<FileTagsResult> {
    return invoke<FileTagsResult>('get_file_tags', { request }, signal);
  }

  assignFileTag(request: AssignFileTagRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('assign_file_tag', { request }, signal);
  }

  listFileTags(signal?: AbortSignal): Promise<ListFileTagsResult> {
    return invoke<ListFileTagsResult>('list_file_tags', undefined, signal);
  }

  createFileTag(request: CreateFileTagRequest, signal?: AbortSignal): Promise<FileTag> {
    return invoke<FileTag>('create_file_tag', { request }, signal);
  }

  updateFileTag(request: UpdateFileTagRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('update_file_tag', { request }, signal);
  }

  deleteFileTag(request: DeleteFileTagRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('delete_file_tag', { request }, signal);
  }

  gitFileDiff(request: GitFileDiffRequest, signal?: AbortSignal): Promise<GitFileDiffResult> {
    return invoke<GitFileDiffResult>('get_git_file_diff', { request }, signal);
  }

  gitStage(request: GitStageRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('stage_git_files', { request }, signal);
  }

  gitDiscard(request: GitDiscardRequest, signal?: AbortSignal): Promise<void> {
    return invoke<void>('discard_git_changes', { request }, signal);
  }

  gitStaged(request: GitStagedRequest, signal?: AbortSignal): Promise<GitStagedResult> {
    return invoke<GitStagedResult>('get_git_staged_changes', { request }, signal);
  }

  switchGitBranch(
    request: SwitchGitBranchRequest,
    signal?: AbortSignal,
  ): Promise<SwitchGitBranchResult> {
    return invoke<SwitchGitBranchResult>('switch_git_branch', { request }, signal);
  }

  async startOperation(request: StartOperationRequest, signal?: AbortSignal): Promise<Operation> {
    return operationFromDto(await invoke<OperationDto>('start_operation', { request }, signal));
  }

  findTransferConflicts(
    sources: readonly Location[],
    destination: Location,
    signal?: AbortSignal,
  ): Promise<TransferConflicts> {
    return invoke<TransferConflicts>(
      'find_transfer_conflicts',
      {
        request: { sources, destination },
      },
      signal,
    );
  }

  getLinkOptions(request: LinkOptionsRequest, signal?: AbortSignal): Promise<LinkOptions> {
    return invoke<LinkOptions>('get_link_options', { request }, signal);
  }

  async resolveLinkTarget(location: Location, signal?: AbortSignal): Promise<EntrySummary> {
    return entrySummaryFromDto(
      await invoke<EntrySummaryDto>('resolve_link_target', { request: { location } }, signal),
    );
  }

  async listOperations(signal?: AbortSignal): Promise<Operation[]> {
    return (await invoke<OperationDto[]>('list_operations', undefined, signal)).map(
      operationFromDto,
    );
  }

  async listInterruptedTransfers(signal?: AbortSignal): Promise<InterruptedTransfers> {
    return invoke<InterruptedTransfers>('list_interrupted_transfers', undefined, signal);
  }

  async restartInterruptedTransfer(
    operationId: OperationId,
    options?: { readonly resume?: boolean },
    signal?: AbortSignal,
  ): Promise<Operation> {
    return operationFromDto(
      await invoke<OperationDto>(
        'restart_interrupted_transfer',
        {
          operationId,
          resume: options?.resume === true,
        },
        signal,
      ),
    );
  }

  async discardInterruptedTransfer(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await invoke('discard_interrupted_transfer', { operationId }, signal);
  }

  async cancelOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_operation', { operationId }, signal);
  }

  async undoOperation(operationId: OperationId, signal?: AbortSignal): Promise<Operation> {
    return operationFromDto(await invoke<OperationDto>('undo_operation', { operationId }, signal));
  }

  async pauseOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await invoke('pause_operation', { operationId }, signal);
  }

  async resumeOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await invoke('resume_operation', { operationId }, signal);
  }

  async resolveConflict(request: ResolveConflictRequest, signal?: AbortSignal): Promise<void> {
    await invoke(
      'resolve_operation_conflict',
      {
        operationId: request.operationId,
        request: {
          resolution: request.resolution,
          applyToAllSimilar: request.applyToAllSimilar,
        },
      },
      signal,
    );
  }

  startSearch(request: StartSearchRequest, signal?: AbortSignal): Promise<StartSearchResult> {
    return invoke<StartSearchResult>('start_search', { request }, signal);
  }

  async cancelSearch(searchId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_search', { searchId }, signal);
  }

  startComparison(
    request: StartComparisonRequest,
    signal?: AbortSignal,
  ): Promise<StartComparisonResult> {
    return invoke<StartComparisonResult>('start_comparison', { request }, signal);
  }

  getComparison(
    comparisonId: string,
    options?: { offset?: number; limit?: number; differencesOnly?: boolean },
    signal?: AbortSignal,
  ): Promise<ComparisonPage> {
    return invoke<ComparisonPage>(
      'get_comparison',
      {
        comparisonId,
        offset: options?.offset,
        limit: options?.limit,
        differencesOnly: options?.differencesOnly,
      },
      signal,
    );
  }

  async cancelComparison(comparisonId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_comparison', { comparisonId }, signal);
  }

  startChecksums(
    request: StartChecksumRequest,
    signal?: AbortSignal,
  ): Promise<StartChecksumResult> {
    return invoke<StartChecksumResult>('start_checksums', { request }, signal);
  }

  getChecksums(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<ChecksumPage> {
    // Normalise the wire DTO like the HTTP client does: `error: null` must not read as an error.
    return invoke<ChecksumPageDto>(
      'get_checksums',
      {
        jobId,
        offset: options?.offset,
        limit: options?.limit,
      },
      signal,
    ).then(checksumPageFromDto);
  }

  async cancelChecksums(jobId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_checksums', { jobId }, signal);
  }

  renderChecksumFile(
    jobId: string,
    algorithm: ChecksumAlgorithm,
    signal?: AbortSignal,
  ): Promise<ChecksumFile> {
    return invoke<ChecksumFile>('render_checksum_file', { jobId, request: { algorithm } }, signal);
  }

  saveChecksumFile(
    jobId: string,
    request: SaveChecksumFileRequest,
    signal?: AbortSignal,
  ): Promise<SavedChecksumFile> {
    return invoke<SavedChecksumFile>('save_checksum_file', { jobId, request }, signal);
  }

  verifyChecksumFile(
    jobId: string,
    content: string,
    signal?: AbortSignal,
  ): Promise<VerificationReport> {
    return invoke<VerificationReport>(
      'verify_checksum_file',
      { jobId, request: { content } },
      signal,
    );
  }

  startDuplicateScan(
    request: StartDuplicateScanRequest,
    signal?: AbortSignal,
  ): Promise<StartDuplicateScanResult> {
    return invoke<StartDuplicateScanResult>('start_duplicate_scan', { request }, signal);
  }

  getDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<DuplicatePage> {
    return invoke<DuplicatePage>(
      'get_duplicate_scan',
      {
        scanId,
        offset: options?.offset,
        limit: options?.limit,
      },
      signal,
    );
  }

  async cancelDuplicateScan(scanId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_duplicate_scan', { scanId }, signal);
  }

  startMusicDuplicateScan(
    request: StartMusicDuplicateScanRequest,
    signal?: AbortSignal,
  ): Promise<StartMusicDuplicateScanResult> {
    return invoke<StartMusicDuplicateScanResult>('start_music_duplicate_scan', { request }, signal);
  }

  getMusicDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<MusicDuplicatePage> {
    return invoke<MusicDuplicatePage>(
      'get_music_duplicate_scan',
      {
        scanId,
        offset: options?.offset,
        limit: options?.limit,
      },
      signal,
    );
  }

  async cancelMusicDuplicateScan(scanId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_music_duplicate_scan', { scanId }, signal);
  }

  async forgetFolderView(location: Location, signal?: AbortSignal): Promise<void> {
    await invoke('forget_folder_view', { request: { location } }, signal);
  }

  startSnapshotJob(
    request: StartSnapshotJobRequest,
    signal?: AbortSignal,
  ): Promise<StartSnapshotJobResult> {
    return invoke<StartSnapshotJobResult>('start_snapshot_job', { request }, signal);
  }

  getSnapshotJob(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<SnapshotJobPage> {
    return invoke<SnapshotJobPage>(
      'get_snapshot_job',
      {
        jobId,
        offset: options?.offset,
        limit: options?.limit,
      },
      signal,
    );
  }

  async cancelSnapshotJob(jobId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_snapshot_job', { jobId }, signal);
  }

  startLinkDoctorScan(
    request: StartLinkDoctorScanRequest,
    signal?: AbortSignal,
  ): Promise<StartLinkDoctorScanResult> {
    return invoke<StartLinkDoctorScanResult>('start_link_doctor_scan', { request }, signal);
  }

  getLinkDoctorScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<LinkDoctorPage> {
    return invoke<LinkDoctorPage>(
      'get_link_doctor_scan',
      {
        scanId,
        offset: options?.offset,
        limit: options?.limit,
      },
      signal,
    );
  }

  async cancelLinkDoctorScan(scanId: string, signal?: AbortSignal): Promise<void> {
    await invoke('cancel_link_doctor_scan', { scanId }, signal);
  }

  findLinkReplacements(
    request: FindLinkReplacementsRequest,
    signal?: AbortSignal,
  ): Promise<FindLinkReplacementsResult> {
    return invoke<FindLinkReplacementsResult>('find_link_replacements', { request }, signal);
  }

  generateSyncPlan(
    comparisonId: string,
    request: GenerateSyncPlanRequest,
    signal?: AbortSignal,
  ): Promise<SyncPlan> {
    return invoke<SyncPlan>(
      'generate_sync_plan',
      {
        comparisonId,
        request: {
          mode: request.mode,
          include: [...(request.include ?? [])],
          exclude: [...(request.exclude ?? [])],
        },
      },
      signal,
    );
  }

  applySyncPlan(
    comparisonId: string,
    request: ApplySyncPlanRequest,
    signal?: AbortSignal,
  ): Promise<ApplySyncPlanResult> {
    return invoke<ApplySyncPlanResult>(
      'apply_sync_plan',
      {
        comparisonId,
        request: {
          items: request.items.map(syncPlanItemToDto),
          ...(request.conflictPolicy === undefined
            ? {}
            : { conflictPolicy: request.conflictPolicy }),
        },
      },
      signal,
    );
  }

  listActions(signal?: AbortSignal): Promise<ActionDescriptor[]> {
    return invoke<ActionDescriptor[]>('list_actions', undefined, signal);
  }

  invokeAction(request: InvokeActionRequest, signal?: AbortSignal): Promise<ActionResult> {
    return invoke<ActionResult>(
      'invoke_action',
      {
        actionId: request.actionId,
        request: { parameters: request.parameters, context: request.context },
      },
      signal,
    );
  }

  openPluginPanel(
    pluginId: PluginId,
    actionId: string,
    location: Location,
    bounds: import('./file-manager-client').PluginPanelBounds,
    theme: 'light' | 'dark',
  ): Promise<string> {
    return invoke<string>('open_plugin_panel', {
      request: { pluginId, actionId, location, bounds, theme },
    });
  }

  updatePluginPanelBounds(
    label: string,
    bounds: import('./file-manager-client').PluginPanelBounds,
  ): Promise<void> {
    return invoke<void>('update_plugin_panel_bounds', { label, bounds });
  }

  setPluginPanelVisible(label: string, visible: boolean): Promise<void> {
    return invoke<void>('set_plugin_panel_visible', { label, visible });
  }

  setPluginPanelTheme(label: string, theme: 'light' | 'dark'): Promise<void> {
    return invoke<void>('set_plugin_panel_theme', { label, theme });
  }

  closePluginPanel(label: string): Promise<void> {
    return invoke<void>('close_plugin_panel', { label });
  }

  listPlugins(signal?: AbortSignal): Promise<PluginDescriptor[]> {
    return invoke<PluginDescriptor[]>('list_plugins', undefined, signal);
  }

  async setPluginEnabled(
    pluginId: PluginId,
    enabled: boolean,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke(enabled ? 'enable_plugin' : 'disable_plugin', { pluginId }, signal);
  }

  renderPluginPreview(
    pluginId: PluginId,
    location: Location,
    signal?: AbortSignal,
  ): Promise<PluginPreviewResult> {
    return invoke<PluginPreviewResult>(
      'render_plugin_preview',
      {
        pluginId,
        request: { location },
      },
      signal,
    );
  }

  getPluginLogs(pluginId: PluginId, signal?: AbortSignal): Promise<PluginLogEntry[]> {
    return invoke<PluginLogEntry[]>('get_plugin_logs', { pluginId }, signal);
  }

  getPluginIconThemeAsset(
    pluginId: PluginId,
    assetPath: string,
    signal?: AbortSignal,
  ): Promise<string> {
    return invoke<string>('get_plugin_icon_theme_asset', { pluginId, path: assetPath }, signal);
  }

  /** TODO(0034): full EventBus → Tauri channel parity; connects the minimal skeleton for now. */
  async subscribe(listener: (event: BackendEvent) => void): Promise<Unsubscribe> {
    const unsubscribeListener = this.eventStream.listeners.subscribe(listener);
    await this.eventStream.connect();
    return () => {
      unsubscribeListener();
    };
  }

  onResynchronise(listener: () => void): Unsubscribe {
    return this.eventStream.resynchronise.subscribe(listener);
  }

  disconnect(): void {
    this.eventStream.close();
  }

  getLlmDiscoveryStatus(): Promise<LlmDiscoveryStatus> {
    return invoke('llm_discovery_status');
  }

  detectLocalLlmServers(): Promise<DetectedLlmServer[]> {
    return invoke('detect_local_llm_servers');
  }

  chooseLlmDiscovery(choice: LlmDiscoveryChoice): Promise<void> {
    return invoke('choose_llm_discovery', { choice });
  }

  listLlmProfilePresets(signal?: AbortSignal): Promise<LlmProfilePreset[]> {
    return invoke<LlmProfilePreset[]>('list_llm_profile_presets', undefined, signal);
  }

  streamFileAssistantReply(
    request: FileAssistantRequest,
    onEvent: (event: FileAssistantEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    const events = new Channel<FileAssistantEvent>(onEvent);
    return invoke<void>(
      'stream_file_assistant_reply',
      {
        request: {
          requestId: request.requestId,
          profileId: request.profileId,
          fileName: request.fileName,
          messages: request.messages,
        },
        events,
      },
      signal,
    );
  }

  cancelFileAssistantReply(requestId: string): Promise<void> {
    return invoke<void>('cancel_file_assistant_reply', { request: { requestId } });
  }

  listChatConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversationSummary[]> {
    return invoke<ChatConversationSummary[]>('list_chat_conversations', { workspaceId }, signal);
  }

  createChatConversation(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>('create_chat_conversation', { workspaceId }, signal);
  }

  getChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>(
      'get_chat_conversation',
      { workspaceId, conversationId },
      signal,
    );
  }

  renameChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    title: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>(
      'rename_chat_conversation',
      {
        workspaceId,
        conversationId,
        request: { title },
      },
      signal,
    );
  }

  chatFiles(folder: string, signal?: AbortSignal): Promise<ChatFiles> {
    return invoke<ChatFiles>('chat_files', { folder }, signal);
  }

  chatSkills(folder: string | undefined, signal?: AbortSignal): Promise<readonly ChatSkill[]> {
    return invoke<ChatSkill[]>('chat_skills', { folder: folder ?? null }, signal);
  }

  listAgentCheckpoints(key: string, signal?: AbortSignal): Promise<readonly AgentCheckpoint[]> {
    return invoke<AgentCheckpoint[]>('list_agent_checkpoints', { key }, signal);
  }

  getAgentFriction(signal?: AbortSignal): Promise<AgentFrictionReport> {
    return invoke<AgentFrictionReport>('get_agent_friction', undefined, signal);
  }

  listAgentLessons(signal?: AbortSignal): Promise<AgentLessons> {
    return invoke<AgentLessons>('list_agent_lessons', undefined, signal);
  }

  rememberAgentLesson(
    request: RememberAgentLessonRequest,
    signal?: AbortSignal,
  ): Promise<AgentLesson> {
    return invoke<AgentLesson>('remember_agent_lesson', { request }, signal);
  }

  setAgentLessonStatus(
    id: string,
    status: AgentLessonStatus,
    signal?: AbortSignal,
  ): Promise<AgentLesson> {
    return invoke<AgentLesson>('set_agent_lesson_status', { id, request: { status } }, signal);
  }

  deleteAgentLesson(id: string, signal?: AbortSignal): Promise<void> {
    return invoke<void>('delete_agent_lesson', { id }, signal);
  }

  rewindAgentFiles(
    request: RewindAgentFilesRequest,
    signal?: AbortSignal,
  ): Promise<AgentRewindReport> {
    return invoke<AgentRewindReport>('rewind_agent_files', { request }, signal);
  }

  forkChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>(
      'fork_chat_conversation',
      {
        workspaceId,
        conversationId,
        request: { keep },
      },
      signal,
    );
  }

  rewindChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>(
      'rewind_chat_conversation',
      {
        workspaceId,
        conversationId,
        request: { keep },
      },
      signal,
    );
  }

  deleteChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('delete_chat_conversation', { workspaceId, conversationId }, signal);
  }

  streamChatReply(
    request: ChatReplyRequest,
    onEvent: (event: ChatReplyEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    const events = new Channel<ChatReplyEvent>(onEvent);
    return invoke<void>('stream_chat_reply', { request, events }, signal);
  }

  cancelChatReply(requestId: string): Promise<void> {
    return invoke<void>('cancel_chat_reply', { request: { requestId } });
  }

  decideFileApproval(answer: FileApprovalAnswer): Promise<boolean> {
    return invoke<boolean>('decide_file_approval', { answer });
  }

  mcpServerStatus(): Promise<McpServerStatus[]> {
    return invoke<McpServerStatus[]>('mcp_server_status');
  }

  discardMcpSecret(secret: string): Promise<boolean> {
    return invoke<boolean>('discard_mcp_secret', { secret });
  }

  storeMcpSecret(label: string, value: string): Promise<string> {
    return invoke<{ secret: string }>('store_mcp_secret', { request: { label, value } }).then(
      (reference) => reference.secret,
    );
  }

  generateImages(request: GenerateImagesRequest, signal?: AbortSignal): Promise<ImageBatch> {
    return invoke<ImageBatch>('generate_images', { request }, signal);
  }

  getToolbarLayout(signal?: AbortSignal): Promise<ToolbarLayout | undefined> {
    return invoke<ToolbarLayoutDto | null>('get_toolbar_layout', undefined, signal).then((dto) =>
      dto === null ? undefined : toolbarLayoutFromDto(dto),
    );
  }

  saveToolbarLayout(layout: ToolbarLayout, signal?: AbortSignal): Promise<ToolbarLayout> {
    return invoke<ToolbarLayoutDto>(
      'save_toolbar_layout',
      {
        layout: toolbarLayoutToDto(layout),
      },
      signal,
    ).then(toolbarLayoutFromDto);
  }

  resetToolbarLayout(signal?: AbortSignal): Promise<void> {
    return invoke<void>('reset_toolbar_layout', undefined, signal);
  }

  listImagePrompts(signal?: AbortSignal): Promise<ImagePrompt[]> {
    return invoke<ImagePrompt[]>('list_image_prompts', undefined, signal);
  }

  saveImagePrompt(prompt: ImagePrompt, signal?: AbortSignal): Promise<ImagePrompt> {
    return invoke<ImagePrompt>('save_image_prompt', { prompt }, signal);
  }

  deleteImagePrompt(promptId: string, signal?: AbortSignal): Promise<void> {
    return invoke<void>('delete_image_prompt', { promptId }, signal);
  }

  cancelImageGeneration(requestId: string): Promise<void> {
    return invoke<void>('cancel_image_generation', { request: { requestId } });
  }

  async generatedImageBytes(
    generationId: string,
    imageId: string,
    original: boolean,
    signal?: AbortSignal,
  ): Promise<GeneratedImageBytes> {
    const stored = await invoke<GeneratedImageBytesDto>(
      'get_generated_image_bytes',
      {
        generationId,
        imageId,
        original,
      },
      signal,
    );
    return { bytes: new Uint8Array(stored.bytes), mediaType: stored.mediaType };
  }

  saveGeneratedImage(
    request: SaveGeneratedImageRequest,
    signal?: AbortSignal,
  ): Promise<SaveGeneratedImageResponse> {
    return invoke<SaveGeneratedImageResponse>('save_generated_image', { request }, signal);
  }

  discardImageBatch(generationId: string, signal?: AbortSignal): Promise<void> {
    return invoke<void>('discard_image_batch', { request: { generationId } }, signal);
  }

  async imageGenerationProgress(
    requestId: string,
    signal?: AbortSignal,
  ): Promise<ImageGenerationProgress | undefined> {
    const reported = await invoke<ImageGenerationProgress | null>(
      'get_image_generation_progress',
      {
        requestId,
      },
      signal,
    );
    return reported ?? undefined;
  }

  listLlmProfiles(signal?: AbortSignal): Promise<LlmProfile[]> {
    return invoke<LlmProfile[]>('list_llm_profiles', undefined, signal);
  }

  classifyLlmEndpoint(baseUrl: string, signal?: AbortSignal): Promise<LlmEndpointLocality> {
    return invoke<LlmEndpointLocality>('classify_llm_endpoint', { baseUrl }, signal);
  }

  listLlmRoles(signal?: AbortSignal): Promise<LlmRoles> {
    return invoke<LlmRoles>('list_llm_roles', undefined, signal);
  }

  setLlmRole(role: LlmRole, request: SaveLlmRoleRequest, signal?: AbortSignal): Promise<LlmRoles> {
    return invoke<LlmRoles>('set_llm_role', { role, request }, signal);
  }

  clearLlmRole(role: LlmRole, signal?: AbortSignal): Promise<LlmRoles> {
    return invoke<LlmRoles>('clear_llm_role', { role }, signal);
  }

  grantLlmProfileConsent(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    return invoke<LlmProfile>('grant_llm_profile_consent', { profileId }, signal);
  }

  createLlmProfile(request: SaveLlmProfileRequest, signal?: AbortSignal): Promise<LlmProfile> {
    return invoke<LlmProfile>('create_llm_profile', { request }, signal);
  }

  updateLlmProfile(
    profileId: string,
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return invoke<LlmProfile>('update_llm_profile', { profileId, request }, signal);
  }

  async deleteLlmProfile(
    profileId: string,
    request: DeleteLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke('delete_llm_profile', { profileId, request }, signal);
  }

  cloneLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    return invoke<LlmProfile>('clone_llm_profile', { profileId }, signal);
  }

  exportLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileExport> {
    return invoke<LlmProfileExport>('export_llm_profile', { profileId }, signal);
  }

  activateLlmProfile(
    profileId: string,
    consent: boolean,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return invoke<LlmProfile>('activate_llm_profile', { profileId, consent }, signal);
  }

  testLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileTestResult> {
    return invoke<LlmProfileTestResult>('test_llm_profile', { profileId }, signal);
  }

  discoverLlmProfileModels(profileId: string, signal?: AbortSignal): Promise<string[]> {
    return invoke<string[]>('discover_llm_profile_models', { profileId }, signal);
  }

  discoverLlmProfileDraftModels(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<string[]> {
    return invoke<string[]>('discover_llm_profile_draft_models', { request }, signal);
  }

  discoverLlmProfileDraftModelLimits(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmModelLimits> {
    return invoke<LlmModelLimits>('discover_llm_profile_draft_model_limits', { request }, signal);
  }

  previewDocumentSummary(
    request: PreviewDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummaryPreview> {
    return invoke<DocumentSummaryPreview>('preview_document_summary', { request }, signal);
  }

  generateDocumentSummary(
    request: GenerateDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary> {
    return invoke<DocumentSummary>('generate_document_summary', { request }, signal);
  }

  getDocumentSummary(
    request: GetDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary | null> {
    return invoke<DocumentSummary | null>('get_document_summary', { request }, signal);
  }

  getCorpusThemeStatus(
    request: GetCorpusThemeStatusRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeStatus> {
    return invoke<CorpusThemeStatus>('get_corpus_theme_status', { request }, signal);
  }

  analyzeCorpusThemes(
    request: AnalyzeCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemesResponse> {
    return invoke<CorpusThemesResponse>('analyze_corpus_themes', { request }, signal);
  }

  analyzeVocabularyThemes(
    request: AnalyzeVocabularyThemesRequest,
    signal?: AbortSignal,
  ): Promise<VocabularyThemesResponse> {
    return invoke<VocabularyThemesResponse>('analyze_vocabulary_themes', { request }, signal);
  }

  sampleConceptHits(
    request: SampleConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<ConceptReviewSample> {
    return invoke<ConceptReviewSample>('sample_concept_hits', { request }, signal);
  }

  verifyConceptHits(
    request: VerifyConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<VerifyConceptHitsResponse> {
    return invoke<VerifyConceptHitsResponse>('verify_concept_hits', { request }, signal);
  }

  getThemeGaps(request: ThemeGapsRequest, signal?: AbortSignal): Promise<ThemeGaps> {
    return invoke<ThemeGaps>('get_theme_gaps', { request }, signal);
  }

  proposeThemeConcept(
    request: ProposeThemeConceptRequest,
    signal?: AbortSignal,
  ): Promise<ProposedConcept> {
    return invoke<ProposedConcept>('propose_theme_concept', { request }, signal);
  }

  listCases(request: ListCasesRequest, signal?: AbortSignal): Promise<readonly Case[]> {
    return invoke<readonly Case[]>('list_cases', { request }, signal);
  }

  updateCase(request: UpdateCaseRequest, signal?: AbortSignal): Promise<Case> {
    return invoke<Case>('update_case', { request }, signal);
  }

  exportCase(request: ExportCaseRequest, signal?: AbortSignal): Promise<ExportedCase> {
    return invoke<ExportedCase>('export_case', { request }, signal);
  }

  verifyCaseManifest(request: VerifyManifestRequest, signal?: AbortSignal): Promise<ManifestCheck> {
    return invoke<ManifestCheck>('verify_case_manifest', { request }, signal);
  }

  analyzeConceptCounts(
    request: ConceptAnalysisRequest,
    signal?: AbortSignal,
  ): Promise<ConceptAnalysis> {
    return invoke<ConceptAnalysis>('analyze_concept_counts', { request }, signal);
  }

  listConceptRecords(
    request: ConceptRecordsRequest,
    signal?: AbortSignal,
  ): Promise<ConceptRecords> {
    return invoke<ConceptRecords>('list_concept_records', { request }, signal);
  }

  findBestSentence(request: BestSentenceRequest, signal?: AbortSignal): Promise<BestSentence> {
    return invoke<BestSentence>('find_best_sentence', { request }, signal);
  }

  getLabellingJobs(signal?: AbortSignal): Promise<LabellingJobs> {
    return invoke<LabellingJobs>('get_labelling_jobs', {}, signal);
  }

  cancelLabellingJob(
    request: CancelLabellingJobRequest,
    signal?: AbortSignal,
  ): Promise<LabellingJobs> {
    return invoke<LabellingJobs>('cancel_labelling_job', { request }, signal);
  }

  getStanceJobStatus(request: StanceJobRequest, signal?: AbortSignal): Promise<StanceJobStatus> {
    return invoke<StanceJobStatus>('get_stance_job_status', { request }, signal);
  }

  cancelStanceJob(request: StanceJobRequest, signal?: AbortSignal): Promise<StanceJobStatus> {
    return invoke<StanceJobStatus>('cancel_stance_job', { request }, signal);
  }

  overruleStance(request: OverruleStanceRequest, signal?: AbortSignal): Promise<Stance> {
    return invoke<Stance>('overrule_stance', { request }, signal);
  }

  recordAnalystDecision(
    request: RecordAnalystDecisionRequest,
    signal?: AbortSignal,
  ): Promise<AnalystDecisionAck> {
    return invoke<AnalystDecisionAck>('record_analyst_decision', { request }, signal);
  }

  applyAnalystExamples(
    request: ApplyAnalystExamplesRequest,
    signal?: AbortSignal,
  ): Promise<ApplyAnalystExamplesResponse> {
    return invoke<ApplyAnalystExamplesResponse>('apply_analyst_examples', { request }, signal);
  }

  exportCorpusThemes(
    request: ExportCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<ExportCorpusThemesResponse> {
    return invoke<ExportCorpusThemesResponse>('export_corpus_themes', { request }, signal);
  }

  getCorpusThemeSources(
    request: GetCorpusThemeSourcesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeSources> {
    return invoke<CorpusThemeSources>('get_corpus_theme_sources', { request }, signal);
  }

  previewRag(request: PreviewRagRequest, signal?: AbortSignal): Promise<RagPreview> {
    return invokeCancellableRag<RagPreview>('preview_rag', request, signal);
  }

  generateRagAnswer(
    request: GenerateRagAnswerRequest,
    signal?: AbortSignal,
  ): Promise<GenerateRagAnswerResponse> {
    return invokeCancellableRag<GenerateRagAnswerResponse>('generate_rag_answer', request, signal);
  }

  saveRagConversation(
    request: SaveRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation> {
    return invoke<SavedRagConversation>('save_rag_conversation', { request }, signal);
  }

  listSavedRagConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation[]> {
    return invoke<SavedRagConversation[]>('list_saved_rag_conversations', { workspaceId }, signal);
  }

  deleteRagConversation(
    request: DeleteRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('delete_rag_conversation', { request }, signal);
  }

  resolveRagCitation(
    request: ResolveRagCitationRequest,
    signal?: AbortSignal,
  ): Promise<ResolvedRagCitation> {
    return invoke<ResolvedRagCitation>('resolve_rag_citation', { request }, signal);
  }

  getKnowledgeCapabilities(signal?: AbortSignal): Promise<KnowledgeCapabilities> {
    return invoke<KnowledgeCapabilities>('get_knowledge_capabilities', undefined, signal);
  }

  listKnowledgeRoots(
    request: ListKnowledgeRootsRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeRoot[]> {
    return invoke<KnowledgeRoot[]>('list_knowledge_roots', { request }, signal);
  }

  parseKnowledgeQuery(
    request: ParseKnowledgeQueryRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeQueryInterpretation> {
    return invoke<KnowledgeQueryInterpretation>('parse_knowledge_query', { request }, signal);
  }

  planKnowledgeSearch(
    request: PlanKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchPlan> {
    return invoke<KnowledgeSearchPlan>('plan_knowledge_search', { request }, signal);
  }

  /**
   * `invoke` cannot be aborted, so the abort is forwarded to
   * `cancel_knowledge_search` using the caller's own `requestId` - the same
   * identity the backend coordinator registered (task 0206).
   *
   * The abort is *raced* against the invocation rather than only observed
   * afterwards: a cancel that the host rejects, or a search that finishes
   * anyway, must still reject with `AbortError` for the caller that already
   * gave up. The signal is therefore checked before the call, on the abort
   * event, and again after the await.
   */
  async executeKnowledgeSearch(
    request: ExecuteKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchResult> {
    signal?.throwIfAborted();
    const abortError = (): DOMException =>
      new DOMException('Knowledge search was cancelled', 'AbortError');
    let cancel: (() => void) | undefined;
    const aborted = new Promise<never>((_resolve, reject) => {
      if (signal === undefined) return;
      cancel = (): void => {
        reject(abortError());
        void invoke<void>('cancel_knowledge_search', {
          request: { requestId: request.requestId },
        }).catch((error: unknown) => {
          console.warn('Failed to cancel knowledge search', error);
        });
      };
      signal.addEventListener('abort', cancel, { once: true });
    });
    try {
      const result = await Promise.race([
        invoke<KnowledgeSearchResult>('execute_knowledge_search', { request }),
        aborted,
      ]);
      if (signal?.aborted === true) throw abortError();
      return result;
    } catch (error) {
      if (signal?.aborted === true) throw abortError();
      throw error;
    } finally {
      if (cancel !== undefined) signal?.removeEventListener('abort', cancel);
    }
  }

  cancelKnowledgeSearch(
    request: CancelKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('cancel_knowledge_search', { request }, signal);
  }

  resolveKnowledgeSource(
    request: ResolveKnowledgeSourceRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSourceLocation> {
    return invoke<KnowledgeSourceLocation>('resolve_knowledge_source', { request }, signal);
  }

  /**
   * Answers from an already inspected evidence set (task 0207). `invoke`
   * cannot be aborted, so the abort is raced against the invocation and
   * forwarded to `cancel_knowledge_answer` with the caller's own `requestId`,
   * exactly as {@link executeKnowledgeSearch} does for retrieval.
   */
  async generateKnowledgeAnswer(
    request: GenerateKnowledgeAnswerRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeAnswer> {
    signal?.throwIfAborted();
    const abortError = (): DOMException =>
      new DOMException('Knowledge answer generation was cancelled', 'AbortError');
    let cancel: (() => void) | undefined;
    const aborted = new Promise<never>((_resolve, reject) => {
      if (signal === undefined) return;
      cancel = (): void => {
        reject(abortError());
        void invoke<void>('cancel_knowledge_answer', {
          request: { requestId: request.requestId },
        }).catch((error: unknown) => {
          console.warn('Failed to cancel knowledge answer', error);
        });
      };
      signal.addEventListener('abort', cancel, { once: true });
    });
    try {
      const answer = await Promise.race([
        invoke<KnowledgeAnswer>('generate_knowledge_answer', { request }),
        aborted,
      ]);
      if (signal?.aborted === true) throw abortError();
      return answer;
    } catch (error) {
      if (signal?.aborted === true) throw abortError();
      throw error;
    } finally {
      if (cancel !== undefined) signal?.removeEventListener('abort', cancel);
    }
  }

  cancelKnowledgeAnswer(
    request: CancelKnowledgeAnswerRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('cancel_knowledge_answer', { request }, signal);
  }

  listConnections(signal?: AbortSignal): Promise<Connection[]> {
    return invoke<Connection[]>('list_connections', undefined, signal);
  }

  createConnection(request: CreateConnectionRequest, signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('create_connection', { request }, signal);
  }

  getConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('get_connection', { connectionId }, signal);
  }

  updateConnection(
    connectionId: ConnectionId,
    request: UpdateConnectionRequest,
    signal?: AbortSignal,
  ): Promise<Connection> {
    return invoke<Connection>('update_connection', { connectionId, request }, signal);
  }

  async deleteConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<void> {
    await invoke('delete_connection', { connectionId }, signal);
  }

  connectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('connect_connection', { connectionId }, signal);
  }

  disconnectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('disconnect_connection', { connectionId }, signal);
  }

  testConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('test_connection', { connectionId }, signal);
  }

  async beginOneDriveAuthorization(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<BeginOneDriveAuthorizationResponse> {
    const response = await invoke<BeginOneDriveAuthorizationResponse>(
      'begin_onedrive_authorization',
      { connectionId },
      signal,
    );
    await openUrl(trustedOneDriveAuthorizationUrl(response.authorizationUrl));
    return response;
  }

  listOneDriveDrives(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<OneDriveDriveOptions> {
    return invoke<OneDriveDriveOptions>('list_onedrive_drives', { connectionId }, signal);
  }

  getOneDriveAuthorizationAttempt(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return invoke<OneDriveAuthorizationAttempt>(
      'get_onedrive_authorization_attempt',
      {
        attemptId,
      },
      signal,
    );
  }

  cancelOneDriveAuthorization(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return invoke<OneDriveAuthorizationAttempt>(
      'cancel_onedrive_authorization',
      { attemptId },
      signal,
    );
  }

  probeSshHostKey(connectionId: ConnectionId, signal?: AbortSignal): Promise<HostKeyProbe> {
    return invoke<HostKeyProbe>('probe_ssh_host_key', { connectionId }, signal);
  }

  async acceptSshHostKey(
    connectionId: ConnectionId,
    fingerprint: string,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke('accept_ssh_host_key', { connectionId, request: { fingerprint } }, signal);
  }

  previewSshConfigImport(signal?: AbortSignal): Promise<SshConfigPreview> {
    return invoke<SshConfigPreview>('preview_ssh_config_import', {}, signal);
  }

  importSshConfig(
    aliases: readonly string[],
    signal?: AbortSignal,
  ): Promise<SshConfigImportResult> {
    return invoke<SshConfigImportResult>(
      'import_ssh_config',
      { request: { aliases: [...aliases] } },
      signal,
    );
  }

  async answerSshPrompt(
    promptId: string,
    answers: readonly string[] | null,
    signal?: AbortSignal,
  ): Promise<void> {
    await invoke(
      'answer_ssh_prompt',
      { promptId, request: { answers: answers === null ? null : [...answers] } },
      signal,
    );
  }
}

delegateMethods(TauriFileManagerClient, { documentPreviewClient: TauriDocumentPreviewClient });
