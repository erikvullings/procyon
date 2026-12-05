import { getVersion } from '@tauri-apps/api/app';
import { Channel, convertFileSrc, invoke as tauriInvoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { openUrl } from '@tauri-apps/plugin-opener';
import { relaunch } from '@tauri-apps/plugin-process';
import type {
  AcceptSemanticInstallationOfferRequest,
  ActionDescriptor,
  ActionResult,
  AgentCheckpoint,
  AgentRewindReport,
  AnalyzeCorpusThemesRequest,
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
  BackendEvent,
  BeginOneDriveAuthorizationResponse,
  CalculateFolderSizeRequest,
  CalculateFolderSizeResult,
  CancelKnowledgeAnswerRequest,
  CancelKnowledgeSearchRequest,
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
  ComparisonPage,
  CompleteSemanticModelMigrationRequest,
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
  CreateFileTagRequest,
  CreateSemanticIndexRemovalPlanRequest,
  CreateSemanticInstallationOfferRequest,
  CreateWorkspaceRequest,
  CsvGeoOptions,
  DeleteFileTagRequest,
  DeleteLlmProfileRequest,
  DeleteRagConversationRequest,
  DeleteSemanticVocabularyImpact,
  DetectedLlmServer,
  DiagnosticsResult,
  DirectorySnapshot,
  DiscoverApplicationUninstallCandidatesRequest,
  DiscoverApplicationUninstallCandidatesResult,
  DocumentSummary,
  DocumentSummaryPreview,
  DocxPreview,
  DocxPreviewResource,
  DocxPreviewSessionRequest,
  DraftNoteRequest,
  DuplicatePage,
  EditableFile,
  EditableFileSave,
  EntryMetadata,
  EntryMetadataRequest,
  EntrySummary,
  ExecuteKnowledgeSearchRequest,
  ExportCorpusThemesRequest,
  ExportCorpusThemesResponse,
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
  GeoDocument,
  GeoMessage,
  GeoMinify,
  GeoMinifyPreview,
  GeoTargetFormat,
  GetCorpusThemeSourcesRequest,
  GetCorpusThemeStatusRequest,
  GetDocumentSummaryRequest,
  GetSemanticFolderStatusRequest,
  GitFileHistoryRequest,
  GitFileHistoryResult,
  GitRepositoryRequest,
  GitRepositoryResult,
  HostKeyProbe,
  ImageBatch,
  ImageGenerationProgress,
  ImageGpsEntry,
  ImageMetadata,
  ImagePrompt,
  ImageSummary,
  ImportSemanticLocalModelRequest,
  InspectAttributesResult,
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
  LinkDoctorPage,
  LinkOptions,
  LinkOptionsRequest,
  ListDirectoryRequest,
  ListFileTagsResult,
  ListKnowledgeRootsRequest,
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
  McpServerStatus,
  MoveSemanticDataRequest,
  MusicDuplicatePage,
  NavigateRequest,
  Note,
  NoteDraft,
  NotesSearchResult,
  NotesSetup,
  OneDriveAuthorizationAttempt,
  OpenDocxPreviewRequest,
  OpenPptxPreviewRequest,
  OpenSqliteViewRequest,
  OpenStructuredViewRequest,
  Operation,
  OperationId,
  ParseKnowledgeQueryRequest,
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
  QuerySqliteViewRequest,
  RagPreview,
  ReadDocxPreviewResourceRequest,
  ReadFileRangeRequest,
  ReadPptxPreviewPdfRequest,
  ReadStructuredJsonWindowRequest,
  ReadStructuredRowsRequest,
  RemoveApplicationDockIconRequest,
  RemoveApplicationDockIconResult,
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
  SaveChecksumFileRequest,
  SavedChecksumFile,
  SavedRagConversation,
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
  SetPaneActivityRequest,
  Settings,
  SnapshotJobPage,
  SpotlightComment,
  SqliteQueryResult,
  SqliteView,
  SqliteViewSessionRequest,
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
  TransferConflicts,
  UninstallSemanticComponentsRequest,
  Unsubscribe,
  UpdateConnectionRequest,
  UpdateFileTagRequest,
  UpdateGemmaMediaRequest,
  UpdateSemanticEligibilityOverridesRequest,
  UpdateSemanticRootWorkspacesRequest,
  UpdateStructuredViewRequest,
  VerificationReport,
  Volume,
  WorkspaceCommand,
  WorkspaceId,
  WorkspaceProjection,
  WorkspaceSummary,
} from '../../models';
import { checksumPageFromDto } from '../../models/checksum';
import { syncPlanItemToDto } from '../../models/comparison';
import { entryMetadataFromDto, entrySummaryFromDto } from '../../models/entry';
import { directorySnapshotFromDto } from '../../models/snapshot';
import type { ToolbarLayout } from '../../models/toolbar-layout';
import type { OrganizerRequest, OrganizerResponse } from '../../models/watched-folders';
import { workspaceProjectionFromDto } from '../../models/workspace';
import { perfEnd, perfStart, setPerfSink } from '../../utilities/perf';
import { TauriEventStream } from '../events/tauri-event-stream';
import type { ChecksumPageDto } from '../generated/models/checksumPageDto';
import type { DirectorySnapshotDto } from '../generated/models/directorySnapshotDto';
import type { EntryMetadataDto } from '../generated/models/entryMetadataDto';
import type { EntrySummaryDto } from '../generated/models/entrySummaryDto';
import type { OperationDto } from '../generated/models/operationDto';
import type { SettingsDto } from '../generated/models/settingsDto';
import type { ToolbarLayoutDto } from '../generated/models/toolbarLayoutDto';
import type { WorkspaceDto } from '../generated/models/workspaceDto';
import type { FileManagerClient, NativeFileDrop, WindowChrome } from './file-manager-client';
import { trustedOneDriveAuthorizationUrl } from './onedrive-authorization-url';
import { operationFromDto } from './operation-mapping';
import { settingsFromDto, settingsToDto } from './settings-mapping';
import { toCommandError } from './tauri-command-error';
import { toolbarLayoutFromDto, toolbarLayoutToDto } from './toolbar-layout-mapping';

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

/** `invoke`, rejecting with an `Error` that carries the backend's message. */
async function invoke<T>(...call: Parameters<typeof tauriInvoke>): Promise<T> {
  const started = perfStart();
  try {
    return await tauriInvoke<T>(...call);
  } catch (rejection) {
    throw toCommandError(call[0], rejection);
  } finally {
    perfEnd(`invoke:${call[0]}`, started);
  }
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

/**
 * Tauri transport adapter, calling `FileManagerService` through `invoke`
 * (spec §11, §12). Only commands registered on the Rust side (task 0015) are
 * implemented; the rest throw {@link NotImplementedError} naming the task
 * that will add their command, mirroring `HttpFileManagerClient`.
 */
export class TauriFileManagerClient implements FileManagerClient {
  readonly supportsAppUpdates = true;
  readonly supportsAppDataRemoval = true;

  openExternalUrl(url: string): Promise<void> {
    return openUrl(url);
  }
  private readonly eventStream = new TauriEventStream();
  readonly connection = this.eventStream.status;

  constructor() {
    installPerfLogging();
  }

  cacheArchivePassword(request: ArchiveCredentialRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('cache_archive_password', { request });
  }

  listArchiveEdits(_signal?: AbortSignal): Promise<ArchiveEdit[]> {
    return invoke<ArchiveEdit[]>('list_archive_edits');
  }

  resolveArchiveEdit(request: ResolveArchiveEditRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('resolve_archive_edit', { request });
  }

  async getRuntimeCapabilities(_signal?: AbortSignal): Promise<RuntimeCapabilities> {
    return invoke<RuntimeCapabilities>('get_runtime_capabilities');
  }

  async getSemanticComponentCapabilities(
    _signal?: AbortSignal,
  ): Promise<SemanticComponentCapabilities> {
    return invoke<SemanticComponentCapabilities>('get_semantic_component_capabilities');
  }

  async getSemanticComponentStatus(_signal?: AbortSignal): Promise<SemanticComponentStatus> {
    return invoke<SemanticComponentStatus>('get_semantic_component_status');
  }

  async listSemanticComponentProfiles(_signal?: AbortSignal): Promise<SemanticModelProfile[]> {
    return invoke<SemanticModelProfile[]>('list_semantic_component_profiles');
  }

  async getGemmaLibrarySetup(
    _signal?: AbortSignal,
  ): Promise<import('../../models/semantic-components').GemmaLibrarySetup | null> {
    return invoke('get_semantic_gemma_library_setup');
  }

  async initializeGemmaLibrary(
    request: import('../../models/semantic-components').InitializeGemmaLibraryRequest,
    _signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('initialize_semantic_gemma_library', { request });
  }

  async createSemanticComponentInstallationOffer(
    request: CreateSemanticInstallationOfferRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticInstallationOffer> {
    return invoke<SemanticInstallationOffer>('create_semantic_component_installation_offer', {
      request,
    });
  }

  async acceptSemanticComponentInstallationOffer(
    request: AcceptSemanticInstallationOfferRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticInstallReceipt> {
    return invoke<SemanticInstallReceipt>('accept_semantic_component_installation_offer', {
      request,
    });
  }

  async pauseSemanticComponentIndexing(_signal?: AbortSignal): Promise<void> {
    return invoke<void>('pause_semantic_component_indexing');
  }

  async resumeSemanticComponentIndexing(_signal?: AbortSignal): Promise<void> {
    return invoke<void>('resume_semantic_component_indexing');
  }

  async createSemanticComponentIndexRemovalPlan(
    request: CreateSemanticIndexRemovalPlanRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalPlan> {
    return invoke<SemanticIndexRemovalPlan>('create_semantic_component_index_removal_plan', {
      request,
    });
  }

  async confirmSemanticComponentIndexRemoval(
    request: ConfirmSemanticIndexRemovalRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalReceipt> {
    return invoke<SemanticIndexRemovalReceipt>('confirm_semantic_component_index_removal', {
      request,
    });
  }

  async moveSemanticComponentData(
    request: MoveSemanticDataRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticDataMoveReceipt> {
    return invoke<SemanticDataMoveReceipt>('move_semantic_component_data', { request });
  }

  async uninstallSemanticComponents(
    request: UninstallSemanticComponentsRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticUninstallReceipt> {
    return invoke<SemanticUninstallReceipt>('uninstall_semantic_components', { request });
  }

  async installSemanticComponentWorkerPatch(
    request: InstallSemanticWorkerPatchRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticWorkerPatchResponse> {
    return invoke<SemanticWorkerPatchResponse>('install_semantic_component_worker_patch', {
      request,
    });
  }

  async importSemanticComponentLocalModel(
    request: ImportSemanticLocalModelRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return invoke<SemanticModelMigrationPlan>('import_semantic_component_local_model', { request });
  }

  async planSemanticComponentModelMigration(
    request: PlanSemanticModelMigrationRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return invoke<SemanticModelMigrationPlan>('plan_semantic_component_model_migration', {
      request,
    });
  }

  async confirmSemanticComponentModelMigration(
    request: ConfirmSemanticModelMigrationRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return invoke<SemanticModelMigrationProgress>('confirm_semantic_component_model_migration', {
      request,
    });
  }

  async checkpointSemanticComponentModelMigration(
    request: CheckpointSemanticModelMigrationRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return invoke<SemanticModelMigrationProgress>('checkpoint_semantic_component_model_migration', {
      request,
    });
  }

  async completeSemanticComponentModelMigration(
    request: CompleteSemanticModelMigrationRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticModelSelection> {
    return invoke<SemanticModelSelection>('complete_semantic_component_model_migration', {
      request,
    });
  }

  async getSemanticOcrStatus(_signal?: AbortSignal): Promise<SemanticOcrStatus> {
    return invoke<SemanticOcrStatus>('get_semantic_ocr_status');
  }

  async setSemanticOcrConsent(enabled: boolean, _signal?: AbortSignal): Promise<SemanticOcrStatus> {
    return invoke<SemanticOcrStatus>('set_semantic_ocr_consent', {
      request: { enabled },
    });
  }

  async setSemanticOcrReplaceOriginal(
    enabled: boolean,
    _signal?: AbortSignal,
  ): Promise<SemanticOcrStatus> {
    return invoke<SemanticOcrStatus>('set_semantic_ocr_replace_original', {
      request: { enabled },
    });
  }

  async startSemanticOcrRemediation(
    request: StartSemanticOcrRemediationRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticOcrJob> {
    return invoke<SemanticOcrJob>('start_semantic_ocr_remediation', { request });
  }

  async cancelSemanticOcrRemediation(
    jobId: string,
    _signal?: AbortSignal,
  ): Promise<SemanticOcrJob> {
    return invoke<SemanticOcrJob>('cancel_semantic_ocr_remediation', {
      request: { jobId },
    });
  }

  async getSemanticLibraryCapabilities(
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryCapabilities> {
    return invoke<SemanticLibraryCapabilities>('get_semantic_library_capabilities');
  }

  async getSemanticLibraryStatus(_signal?: AbortSignal): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('get_semantic_library_status');
  }

  async updateGemmaMedia(
    request: UpdateGemmaMediaRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('update_gemma_media', { request });
  }

  async rescanSemanticRoot(rootId: string, _signal?: AbortSignal): Promise<void> {
    await invoke<void>('rescan_semantic_root', { rootId });
  }

  async dismissSemanticFailedSources(rootId: string, _signal?: AbortSignal): Promise<void> {
    await invoke<void>('dismiss_semantic_failed_sources', { rootId });
  }

  async listSemanticVocabularies(_signal?: AbortSignal): Promise<readonly SemanticVocabulary[]> {
    return invoke<SemanticVocabulary[]>('list_semantic_vocabularies');
  }

  async importSemanticVocabulary(
    skosJson: string,
    _signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    return invoke<SemanticVocabulary>('import_semantic_vocabulary', {
      request: { skosJson },
    });
  }

  async exportSemanticVocabulary(vocabularyId: string, _signal?: AbortSignal): Promise<string> {
    const response = await invoke<{ skosJson: string }>('export_semantic_vocabulary', {
      request: { vocabularyId },
    });
    return response.skosJson;
  }

  async attachSemanticVocabulary(
    request: AttachSemanticVocabularyRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    return invoke<SemanticVocabulary>('attach_semantic_vocabulary', { request });
  }

  async reviewSemanticConceptCandidate(
    request: ReviewConceptCandidateRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    return invoke<SemanticVocabulary>('review_semantic_concept_candidate', { request });
  }

  async deleteSemanticVocabulary(
    vocabularyId: string,
    confirmAffected: boolean,
    _signal?: AbortSignal,
  ): Promise<DeleteSemanticVocabularyImpact> {
    return invoke<DeleteSemanticVocabularyImpact>('delete_semantic_vocabulary', {
      request: { vocabularyId, confirmAffected },
    });
  }

  async getSemanticFolderStatus(
    request: GetSemanticFolderStatusRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticFolderStatus> {
    return invoke<SemanticFolderStatus>('get_semantic_folder_status', { request });
  }

  async previewSemanticEnrolment(
    request: PreviewSemanticEnrolmentRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticEnrolmentPreview> {
    return invoke<SemanticEnrolmentPreview>('preview_semantic_enrolment', { request });
  }

  async confirmSemanticEnrolment(
    request: ConfirmSemanticEnrolmentRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('confirm_semantic_enrolment', { request });
  }

  async planSemanticExclusion(
    request: PlanSemanticExclusionRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticExclusionPlan> {
    return invoke<SemanticExclusionPlan>('plan_semantic_exclusion', { request });
  }

  async confirmSemanticExclusion(
    request: ConfirmSemanticExclusionRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('confirm_semantic_exclusion', { request });
  }

  async resumeSemanticCleanup(
    request: ResumeSemanticCleanupRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('resume_semantic_cleanup', { request });
  }

  async pauseSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('pause_semantic_library', { request });
  }

  async resumeSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('resume_semantic_library', { request });
  }

  async updateSemanticEligibilityOverrides(
    request: UpdateSemanticEligibilityOverridesRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('update_semantic_eligibility_overrides', { request });
  }

  async updateSemanticRootWorkspaces(
    request: UpdateSemanticRootWorkspacesRequest,
    _signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return invoke<SemanticLibraryStatus>('update_semantic_root_workspaces', { request });
  }

  async getDiagnostics(_signal?: AbortSignal): Promise<DiagnosticsResult> {
    return invoke<DiagnosticsResult>('get_diagnostics');
  }

  async recordFrontendDiagnostic(error: FrontendDiagnostic, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('record_frontend_diagnostic', { error });
  }

  async getSystemLocations(_signal?: AbortSignal): Promise<SystemLocation[]> {
    return invoke<SystemLocation[]>('get_system_locations');
  }

  async getVolumes(_signal?: AbortSignal): Promise<Volume[]> {
    return invoke<Volume[]>('get_volumes');
  }

  async getHomeDirectory(_signal?: AbortSignal): Promise<string | undefined> {
    return (await invoke<string | null>('get_home_directory')) ?? undefined;
  }

  async expandEnvironmentPath(path: string, _signal?: AbortSignal): Promise<string> {
    return invoke<string>('expand_environment_path', { path });
  }

  startNativeDrag(locations: readonly Location[], _signal?: AbortSignal): Promise<void> {
    return invoke<void>('start_native_drag', { locations });
  }

  writeOsClipboardFiles(locations: readonly Location[], _signal?: AbortSignal): Promise<boolean> {
    return invoke<boolean>('write_os_clipboard_files', { locations });
  }

  readOsClipboardFiles(_signal?: AbortSignal): Promise<Location[]> {
    return invoke<Location[]>('read_os_clipboard_files');
  }

  showPlatformContextMenu(locations: readonly Location[], _signal?: AbortSignal): Promise<void> {
    return invoke<void>('show_platform_context_menu', { locations });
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

  async setWindowTitle(title: string): Promise<void> {
    document.title = title;
    try {
      await getCurrentWindow().setTitle(title);
    } catch {
      // Not running inside a Tauri window, or the title was rejected.
    }
  }

  async setWindowChrome(chrome: WindowChrome): Promise<void> {
    try {
      const win = getCurrentWindow();
      await win.setBackgroundColor(chrome.background);
      await win.setTheme(chrome.theme);
      // Windows draws its own caption, which otherwise stays at the OS chrome colour.
      await invoke('set_caption_colours', {
        background: chrome.background,
        foreground: chrome.foreground,
      });
    } catch {
      // Cosmetic only; ignore hosts that lack a window or the command.
    }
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

  subscribeNativeFileDrops(listener: (drop: NativeFileDrop) => void): Promise<Unsubscribe> {
    // Listen on the *webview*, not the window: depending on how Tauri created it, a window's
    // webview reports OS drops as a webview event (`emit_to_webview`, only reaching Webview-
    // targeted listeners — the macOS case, task 0062 B1) or as a window event emitted to the
    // shared label, which Webview-targeted listeners also receive.
    return getCurrentWebview().onDragDropEvent(async ({ payload }) => {
      if (payload.type !== 'drop') return;
      try {
        const locations = await invoke<Location[]>('native_drag_locations', {
          paths: payload.paths,
        });
        listener({ locations, position: payload.position });
      } catch (error) {
        console.error('native file drop could not be resolved', error);
      }
    });
  }

  async getFileIcon(
    sampleLocationUri: string,
    _signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      return new Uint8Array(await invoke<number[]>('get_file_icon', { uri: sampleLocationUri }));
    } catch {
      return undefined;
    }
  }

  async getThumbnail(
    locationUri: string,
    size: 'small' | 'medium' | 'large',
    _signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      return new Uint8Array(await invoke<number[]>('get_thumbnail', { uri: locationUri, size }));
    } catch {
      return undefined;
    }
  }

  async getFinderTags(locationUri: string, _signal?: AbortSignal): Promise<FinderTags | undefined> {
    try {
      return await invoke<FinderTags>('get_finder_tags', { uri: locationUri });
    } catch {
      return undefined;
    }
  }

  setFinderTags(locationUri: string, tags: FinderTags, _signal?: AbortSignal): Promise<FinderTags> {
    return invoke<FinderTags>('set_finder_tags', { uri: locationUri, request: tags });
  }

  async getSpotlightComment(
    locationUri: string,
    _signal?: AbortSignal,
  ): Promise<SpotlightComment | undefined> {
    try {
      return await invoke<SpotlightComment>('get_spotlight_comment', { uri: locationUri });
    } catch {
      return undefined;
    }
  }

  setSpotlightComment(
    locationUri: string,
    comment: SpotlightComment,
    _signal?: AbortSignal,
  ): Promise<SpotlightComment> {
    return invoke<SpotlightComment>('set_spotlight_comment', {
      uri: locationUri,
      request: comment,
    });
  }

  manageWatchedFolders(request: OrganizerRequest): Promise<OrganizerResponse> {
    return invoke<OrganizerResponse>('manage_watched_folders', { request });
  }

  getNotesSetup(_signal?: AbortSignal): Promise<NotesSetup> {
    return invoke<NotesSetup>('get_notes_setup');
  }

  setNotesRoot(location: Location, _signal?: AbortSignal): Promise<NotesSetup> {
    return invoke<NotesSetup>('set_notes_root', { request: { location } });
  }

  searchNotes(request: SearchNotesRequest, _signal?: AbortSignal): Promise<NotesSearchResult> {
    return invoke<NotesSearchResult>('search_notes', { request });
  }

  readNote(path: string, _signal?: AbortSignal): Promise<Note> {
    return invoke<Note>('read_note', { request: { path } });
  }

  draftNote(request: DraftNoteRequest, _signal?: AbortSignal): Promise<NoteDraft> {
    return invoke<NoteDraft>('draft_note', { request });
  }

  async listFileTemplates(_signal?: AbortSignal): Promise<FileTemplateEntry[]> {
    return invoke<FileTemplateEntry[]>('list_file_templates');
  }

  async getSettings(_signal?: AbortSignal): Promise<Settings> {
    return settingsFromDto(await invoke<SettingsDto>('get_settings'));
  }

  async updateSettings(settings: Settings, _signal?: AbortSignal): Promise<Settings> {
    return settingsFromDto(
      await invoke<SettingsDto>('update_settings', { settings: settingsToDto(settings) }),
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
    await relaunch();
  }

  listWorkspaces(_signal?: AbortSignal): Promise<WorkspaceSummary[]> {
    return invoke<WorkspaceSummary[]>('list_workspaces');
  }

  async startWorkspace(
    workspaceId?: WorkspaceId,
    _signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('start_workspace', { workspaceId }),
      { redirectSessionOnlyTabs: true },
    );
  }

  async createWorkspace(
    request: CreateWorkspaceRequest,
    _signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(await invoke<WorkspaceDto>('create_workspace', { request }));
  }

  async getWorkspace(
    workspaceId: WorkspaceId,
    _signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('get_workspace', { workspaceId }),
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
    _signal?: AbortSignal,
  ): Promise<void> {
    await invoke('delete_workspace', { workspaceId, expectedRevision });
  }

  async openWorkspace(
    workspaceId: WorkspaceId,
    _signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('open_workspace', { workspaceId }),
      {
        redirectSessionOnlyTabs: true,
      },
    );
  }

  async dispatchWorkspaceCommand(
    command: WorkspaceCommand,
    _signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return workspaceProjectionFromDto(
      await invoke<WorkspaceDto>('apply_workspace_command', { command }),
    );
  }

  async navigatePane(request: NavigateRequest, _signal?: AbortSignal): Promise<DirectorySnapshot> {
    return directorySnapshotFromDto(
      await invoke<DirectorySnapshotDto>('navigate_pane', { request }),
    );
  }

  async listDirectory(
    request: ListDirectoryRequest,
    _signal?: AbortSignal,
  ): Promise<DirectorySnapshot> {
    const started = perfStart();
    const dto = await invoke<DirectorySnapshotDto>('list_directory', { request });
    const invoked = perfStart();
    perfEnd('invoke-list_directory', started, { entries: dto.entries.length });
    const snapshot = directorySnapshotFromDto(dto);
    perfEnd('map-snapshot', invoked, { entries: dto.entries.length });
    return snapshot;
  }

  async listDirectoryChildren(
    location: Location,
    showHidden: boolean,
    _signal?: AbortSignal,
  ): Promise<readonly EntrySummary[]> {
    const children = await invoke<EntrySummaryDto[]>('list_directory_children', {
      request: { location, showHidden },
    });
    return children.map(entrySummaryFromDto);
  }

  async getEntryMetadata(
    request: EntryMetadataRequest,
    _signal?: AbortSignal,
  ): Promise<EntryMetadata> {
    return entryMetadataFromDto(await invoke<EntryMetadataDto>('get_entry_metadata', { request }));
  }

  async setPaneActivity(request: SetPaneActivityRequest, _signal?: AbortSignal): Promise<void> {
    await invoke<void>('set_pane_activity', { request });
  }

  readFileRange(request: ReadFileRangeRequest, _signal?: AbortSignal): Promise<FileRangeChunk> {
    return invoke<FileRangeChunk>('read_file_range', { request });
  }

  async previewGeoConversion(
    locations: readonly Location[],
    format: GeoTargetFormat,
    csvWkt: boolean,
    _signal?: AbortSignal,
  ): Promise<GeoConversionReport[]> {
    const response = await invoke<{ reports: GeoConversionReport[] }>('preview_geo_conversion', {
      request: { locations, targetFormat: format, csvWkt },
    });
    return response.reports;
  }

  previewGeoMinify(
    location: Location,
    minify: GeoMinify,
    _signal?: AbortSignal,
  ): Promise<GeoMinifyPreview> {
    return invoke<GeoMinifyPreview>('preview_geo_minify', { request: { location, minify } });
  }

  convertGeoText(
    text: string,
    format: GeoTargetFormat,
    csvWkt: boolean,
    _signal?: AbortSignal,
  ): Promise<{ content: string; extension: string; notes: GeoMessage[] }> {
    return invoke('convert_geo_text', { request: { text, targetFormat: format, csvWkt } });
  }

  parseGeoText(text: string, _signal?: AbortSignal): Promise<GeoDocument> {
    return invoke<GeoDocument>('parse_geo_text', { request: { text } });
  }

  readGeoFile(
    location: Location,
    _signal?: AbortSignal,
    csv?: CsvGeoOptions,
  ): Promise<GeoDocument> {
    return invoke<GeoDocument>('read_geo_file', {
      request: { location, ...(csv === undefined ? {} : { csv }) },
    });
  }

  async readImageGps(
    locations: readonly Location[],
    _signal?: AbortSignal,
  ): Promise<ImageGpsEntry[]> {
    const response = await invoke<{ entries: ImageGpsEntry[] }>('read_image_gps', {
      request: { locations },
    });
    return response.entries;
  }

  async readImageSummaries(
    locations: readonly Location[],
    _signal?: AbortSignal,
  ): Promise<ImageSummary[]> {
    const response = await invoke<{ entries: ImageSummary[] }>('read_image_summaries', {
      request: { locations },
    });
    return response.entries;
  }

  inspectAttributes(
    locations: readonly Location[],
    _signal?: AbortSignal,
  ): Promise<InspectAttributesResult> {
    return invoke<InspectAttributesResult>('inspect_attributes', {
      request: { sources: locations },
    });
  }

  diffFiles(
    left: Location,
    right: Location,
    options?: FileDiffOptions,
    _signal?: AbortSignal,
  ): Promise<FileDiffResult> {
    return invoke<FileDiffResult>('diff_files', {
      request: {
        left,
        right,
        ignoreWhitespace: options?.ignoreWhitespace ?? false,
        ignoreCase: options?.ignoreCase ?? false,
      },
    });
  }

  inspectSplitSet(
    locations: readonly Location[],
    _signal?: AbortSignal,
  ): Promise<InspectSplitSetResult> {
    return invoke<InspectSplitSetResult>('inspect_split_set', {
      request: { locations },
    });
  }

  previewAttributeChange(
    locations: readonly Location[],
    recursive: boolean,
    scope: AttributeScope,
    _signal?: AbortSignal,
  ): Promise<AttributeChangePreview> {
    return invoke<AttributeChangePreview>('preview_attribute_change', {
      request: { sources: locations, recursive, scope },
    });
  }

  readImageMetadata(location: Location, _signal?: AbortSignal): Promise<ImageMetadata> {
    return invoke<ImageMetadata>('read_image_metadata', { request: { location } });
  }

  resolveMetadataTokens(
    request: ResolveMetadataTokensRequest,
    _signal?: AbortSignal,
  ): Promise<ResolveMetadataTokensResult> {
    return invoke<ResolveMetadataTokensResult>('resolve_metadata_tokens', { request });
  }

  mapTileUrlTemplate(): Promise<string> {
    // Served by the desktop host's `procyon-tiles` URI scheme (task 0275). `convertFileSrc`
    // encodes its argument, so a one-letter probe is replaced by the placeholders afterwards.
    const probe = convertFileSrc('x', 'procyon-tiles');
    return Promise.resolve(`${probe.slice(0, -1)}{z}/{x}/{y}`);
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

  openDocxPreview(request: OpenDocxPreviewRequest, _signal?: AbortSignal): Promise<DocxPreview> {
    return invoke<DocxPreview>('open_docx_preview', { request });
  }

  readDocxPreviewResource(
    request: ReadDocxPreviewResourceRequest,
    _signal?: AbortSignal,
  ): Promise<DocxPreviewResource> {
    return invoke<DocxPreviewResource>('read_docx_preview_resource', { request });
  }

  closeDocxPreview(request: DocxPreviewSessionRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('close_docx_preview', { request });
  }

  openPptxPreview(request: OpenPptxPreviewRequest, _signal?: AbortSignal): Promise<PptxPreview> {
    return invoke<PptxPreview>('open_pptx_preview', { request });
  }

  readPptxPreviewPdf(
    request: ReadPptxPreviewPdfRequest,
    _signal?: AbortSignal,
  ): Promise<FileRangeChunk> {
    return invoke<FileRangeChunk>('read_pptx_preview_pdf', { request });
  }

  closePptxPreview(request: PptxPreviewSessionRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('close_pptx_preview', { request });
  }

  openStructuredView(
    request: OpenStructuredViewRequest,
    _signal?: AbortSignal,
  ): Promise<StructuredView> {
    return invoke<StructuredView>('open_structured_view', { request });
  }

  getStructuredViewStatus(
    request: StructuredViewSessionRequest,
    _signal?: AbortSignal,
  ): Promise<StructuredViewStatus> {
    return invoke<StructuredViewStatus>('structured_view_status', { request });
  }

  updateStructuredView(
    request: UpdateStructuredViewRequest,
    _signal?: AbortSignal,
  ): Promise<StructuredView> {
    return invoke<StructuredView>('update_structured_view', { request });
  }

  readStructuredRows(
    request: ReadStructuredRowsRequest,
    _signal?: AbortSignal,
  ): Promise<StructuredRows> {
    return invoke<StructuredRows>('read_structured_rows', { request });
  }

  readStructuredJsonWindow(
    request: ReadStructuredJsonWindowRequest,
    _signal?: AbortSignal,
  ): Promise<StructuredJsonWindow> {
    return invoke<StructuredJsonWindow>('read_structured_json_window', { request });
  }

  searchStructuredRows(
    request: SearchStructuredRowsRequest,
    _signal?: AbortSignal,
  ): Promise<StructuredRowSearch> {
    return invoke<StructuredRowSearch>('search_structured_rows', { request });
  }

  async closeStructuredView(
    request: StructuredViewSessionRequest,
    _signal?: AbortSignal,
  ): Promise<void> {
    await invoke<void>('close_structured_view', { request });
  }

  openSqliteView(request: OpenSqliteViewRequest, _signal?: AbortSignal): Promise<SqliteView> {
    return invoke<SqliteView>('open_sqlite_view', { request });
  }

  querySqliteView(
    request: QuerySqliteViewRequest,
    _signal?: AbortSignal,
  ): Promise<SqliteQueryResult> {
    return invoke<SqliteQueryResult>('query_sqlite_view', { request });
  }

  async closeSqliteView(request: SqliteViewSessionRequest, _signal?: AbortSignal): Promise<void> {
    await invoke<void>('close_sqlite_view', { request });
  }

  loadEditableFile(request: LoadEditableFileRequest, _signal?: AbortSignal): Promise<EditableFile> {
    return invoke<EditableFile>('load_editable_file', { request });
  }

  saveEditableFile(
    request: SaveEditableFileRequest,
    _signal?: AbortSignal,
  ): Promise<EditableFileSave> {
    return invoke<EditableFileSave>('save_editable_file', { request });
  }

  searchInFile(request: SearchInFileRequest, _signal?: AbortSignal): Promise<SearchInFileResult> {
    return invoke<SearchInFileResult>('search_in_file', { request });
  }

  calculateFolderSize(
    request: CalculateFolderSizeRequest,
    _signal?: AbortSignal,
  ): Promise<CalculateFolderSizeResult> {
    return invoke<CalculateFolderSizeResult>('calculate_folder_size', { request });
  }

  archiveSummary(
    request: ArchiveSummaryRequest,
    _signal?: AbortSignal,
  ): Promise<ArchiveSummaryResult> {
    return invoke<ArchiveSummaryResult>('archive_summary', { request });
  }

  scanDiskUsage(request: ScanDiskUsageRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('scan_disk_usage', { request });
  }

  async cancelDiskUsage(scanId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_disk_usage', { scanId });
  }

  discoverApplicationUninstallCandidates(
    request: DiscoverApplicationUninstallCandidatesRequest,
    _signal?: AbortSignal,
  ): Promise<DiscoverApplicationUninstallCandidatesResult> {
    return invoke<DiscoverApplicationUninstallCandidatesResult>(
      'discover_application_uninstall_candidates',
      { request },
    );
  }

  removeApplicationDockIcon(
    request: RemoveApplicationDockIconRequest,
    _signal?: AbortSignal,
  ): Promise<RemoveApplicationDockIconResult> {
    return invoke<RemoveApplicationDockIconResult>('remove_application_dock_icon', { request });
  }

  gitFileHistory(
    request: GitFileHistoryRequest,
    _signal?: AbortSignal,
  ): Promise<GitFileHistoryResult> {
    return invoke<GitFileHistoryResult>('get_file_git_history', { request });
  }

  gitRepository(
    request: GitRepositoryRequest,
    _signal?: AbortSignal,
  ): Promise<GitRepositoryResult> {
    return invoke<GitRepositoryResult>('get_git_repository', { request });
  }

  fileTags(request: FileTagsRequest, _signal?: AbortSignal): Promise<FileTagsResult> {
    return invoke<FileTagsResult>('get_file_tags', { request });
  }

  assignFileTag(request: AssignFileTagRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('assign_file_tag', { request });
  }

  listFileTags(_signal?: AbortSignal): Promise<ListFileTagsResult> {
    return invoke<ListFileTagsResult>('list_file_tags');
  }

  createFileTag(request: CreateFileTagRequest, _signal?: AbortSignal): Promise<FileTag> {
    return invoke<FileTag>('create_file_tag', { request });
  }

  updateFileTag(request: UpdateFileTagRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('update_file_tag', { request });
  }

  deleteFileTag(request: DeleteFileTagRequest, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('delete_file_tag', { request });
  }

  switchGitBranch(
    request: SwitchGitBranchRequest,
    _signal?: AbortSignal,
  ): Promise<SwitchGitBranchResult> {
    return invoke<SwitchGitBranchResult>('switch_git_branch', { request });
  }

  async startOperation(request: StartOperationRequest, _signal?: AbortSignal): Promise<Operation> {
    return operationFromDto(await invoke<OperationDto>('start_operation', { request }));
  }

  findTransferConflicts(
    sources: readonly Location[],
    destination: Location,
    _signal?: AbortSignal,
  ): Promise<TransferConflicts> {
    return invoke<TransferConflicts>('find_transfer_conflicts', {
      request: { sources, destination },
    });
  }

  getLinkOptions(request: LinkOptionsRequest, _signal?: AbortSignal): Promise<LinkOptions> {
    return invoke<LinkOptions>('get_link_options', { request });
  }

  async resolveLinkTarget(location: Location, _signal?: AbortSignal): Promise<EntrySummary> {
    return entrySummaryFromDto(
      await invoke<EntrySummaryDto>('resolve_link_target', { request: { location } }),
    );
  }

  async listOperations(_signal?: AbortSignal): Promise<Operation[]> {
    return (await invoke<OperationDto[]>('list_operations')).map(operationFromDto);
  }

  async listInterruptedTransfers(_signal?: AbortSignal): Promise<InterruptedTransfers> {
    return invoke<InterruptedTransfers>('list_interrupted_transfers');
  }

  async restartInterruptedTransfer(
    operationId: OperationId,
    options?: { readonly resume?: boolean },
    _signal?: AbortSignal,
  ): Promise<Operation> {
    return operationFromDto(
      await invoke<OperationDto>('restart_interrupted_transfer', {
        operationId,
        resume: options?.resume === true,
      }),
    );
  }

  async discardInterruptedTransfer(operationId: OperationId, _signal?: AbortSignal): Promise<void> {
    await invoke('discard_interrupted_transfer', { operationId });
  }

  async cancelOperation(operationId: OperationId, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_operation', { operationId });
  }

  async undoOperation(operationId: OperationId, _signal?: AbortSignal): Promise<Operation> {
    return operationFromDto(await invoke<OperationDto>('undo_operation', { operationId }));
  }

  async pauseOperation(operationId: OperationId, _signal?: AbortSignal): Promise<void> {
    await invoke('pause_operation', { operationId });
  }

  async resumeOperation(operationId: OperationId, _signal?: AbortSignal): Promise<void> {
    await invoke('resume_operation', { operationId });
  }

  async resolveConflict(request: ResolveConflictRequest, _signal?: AbortSignal): Promise<void> {
    await invoke('resolve_operation_conflict', {
      operationId: request.operationId,
      request: {
        resolution: request.resolution,
        applyToAllSimilar: request.applyToAllSimilar,
      },
    });
  }

  startSearch(request: StartSearchRequest, _signal?: AbortSignal): Promise<StartSearchResult> {
    return invoke<StartSearchResult>('start_search', { request });
  }

  async cancelSearch(searchId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_search', { searchId });
  }

  startComparison(
    request: StartComparisonRequest,
    _signal?: AbortSignal,
  ): Promise<StartComparisonResult> {
    return invoke<StartComparisonResult>('start_comparison', { request });
  }

  getComparison(
    comparisonId: string,
    options?: { offset?: number; limit?: number; differencesOnly?: boolean },
    _signal?: AbortSignal,
  ): Promise<ComparisonPage> {
    return invoke<ComparisonPage>('get_comparison', {
      comparisonId,
      offset: options?.offset,
      limit: options?.limit,
      differencesOnly: options?.differencesOnly,
    });
  }

  async cancelComparison(comparisonId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_comparison', { comparisonId });
  }

  startChecksums(
    request: StartChecksumRequest,
    _signal?: AbortSignal,
  ): Promise<StartChecksumResult> {
    return invoke<StartChecksumResult>('start_checksums', { request });
  }

  getChecksums(
    jobId: string,
    options?: { offset?: number; limit?: number },
    _signal?: AbortSignal,
  ): Promise<ChecksumPage> {
    // Normalise the wire DTO like the HTTP client does: `error: null` must not read as an error.
    return invoke<ChecksumPageDto>('get_checksums', {
      jobId,
      offset: options?.offset,
      limit: options?.limit,
    }).then(checksumPageFromDto);
  }

  async cancelChecksums(jobId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_checksums', { jobId });
  }

  renderChecksumFile(
    jobId: string,
    algorithm: ChecksumAlgorithm,
    _signal?: AbortSignal,
  ): Promise<ChecksumFile> {
    return invoke<ChecksumFile>('render_checksum_file', { jobId, request: { algorithm } });
  }

  saveChecksumFile(
    jobId: string,
    request: SaveChecksumFileRequest,
    _signal?: AbortSignal,
  ): Promise<SavedChecksumFile> {
    return invoke<SavedChecksumFile>('save_checksum_file', { jobId, request });
  }

  verifyChecksumFile(
    jobId: string,
    content: string,
    _signal?: AbortSignal,
  ): Promise<VerificationReport> {
    return invoke<VerificationReport>('verify_checksum_file', { jobId, request: { content } });
  }

  startDuplicateScan(
    request: StartDuplicateScanRequest,
    _signal?: AbortSignal,
  ): Promise<StartDuplicateScanResult> {
    return invoke<StartDuplicateScanResult>('start_duplicate_scan', { request });
  }

  getDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    _signal?: AbortSignal,
  ): Promise<DuplicatePage> {
    return invoke<DuplicatePage>('get_duplicate_scan', {
      scanId,
      offset: options?.offset,
      limit: options?.limit,
    });
  }

  async cancelDuplicateScan(scanId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_duplicate_scan', { scanId });
  }

  startMusicDuplicateScan(
    request: StartMusicDuplicateScanRequest,
    _signal?: AbortSignal,
  ): Promise<StartMusicDuplicateScanResult> {
    return invoke<StartMusicDuplicateScanResult>('start_music_duplicate_scan', { request });
  }

  getMusicDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    _signal?: AbortSignal,
  ): Promise<MusicDuplicatePage> {
    return invoke<MusicDuplicatePage>('get_music_duplicate_scan', {
      scanId,
      offset: options?.offset,
      limit: options?.limit,
    });
  }

  async cancelMusicDuplicateScan(scanId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_music_duplicate_scan', { scanId });
  }

  async forgetFolderView(location: Location, _signal?: AbortSignal): Promise<void> {
    await invoke('forget_folder_view', { request: { location } });
  }

  startSnapshotJob(
    request: StartSnapshotJobRequest,
    _signal?: AbortSignal,
  ): Promise<StartSnapshotJobResult> {
    return invoke<StartSnapshotJobResult>('start_snapshot_job', { request });
  }

  getSnapshotJob(
    jobId: string,
    options?: { offset?: number; limit?: number },
    _signal?: AbortSignal,
  ): Promise<SnapshotJobPage> {
    return invoke<SnapshotJobPage>('get_snapshot_job', {
      jobId,
      offset: options?.offset,
      limit: options?.limit,
    });
  }

  async cancelSnapshotJob(jobId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_snapshot_job', { jobId });
  }

  startLinkDoctorScan(
    request: StartLinkDoctorScanRequest,
    _signal?: AbortSignal,
  ): Promise<StartLinkDoctorScanResult> {
    return invoke<StartLinkDoctorScanResult>('start_link_doctor_scan', { request });
  }

  getLinkDoctorScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    _signal?: AbortSignal,
  ): Promise<LinkDoctorPage> {
    return invoke<LinkDoctorPage>('get_link_doctor_scan', {
      scanId,
      offset: options?.offset,
      limit: options?.limit,
    });
  }

  async cancelLinkDoctorScan(scanId: string, _signal?: AbortSignal): Promise<void> {
    await invoke('cancel_link_doctor_scan', { scanId });
  }

  findLinkReplacements(
    request: FindLinkReplacementsRequest,
    _signal?: AbortSignal,
  ): Promise<FindLinkReplacementsResult> {
    return invoke<FindLinkReplacementsResult>('find_link_replacements', { request });
  }

  generateSyncPlan(
    comparisonId: string,
    request: GenerateSyncPlanRequest,
    _signal?: AbortSignal,
  ): Promise<SyncPlan> {
    return invoke<SyncPlan>('generate_sync_plan', {
      comparisonId,
      request: {
        mode: request.mode,
        include: [...(request.include ?? [])],
        exclude: [...(request.exclude ?? [])],
      },
    });
  }

  applySyncPlan(
    comparisonId: string,
    request: ApplySyncPlanRequest,
    _signal?: AbortSignal,
  ): Promise<ApplySyncPlanResult> {
    return invoke<ApplySyncPlanResult>('apply_sync_plan', {
      comparisonId,
      request: {
        items: request.items.map(syncPlanItemToDto),
        ...(request.conflictPolicy === undefined ? {} : { conflictPolicy: request.conflictPolicy }),
      },
    });
  }

  listActions(_signal?: AbortSignal): Promise<ActionDescriptor[]> {
    return invoke<ActionDescriptor[]>('list_actions');
  }

  invokeAction(request: InvokeActionRequest, _signal?: AbortSignal): Promise<ActionResult> {
    return invoke<ActionResult>('invoke_action', {
      actionId: request.actionId,
      request: { parameters: request.parameters, context: request.context },
    });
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

  listPlugins(_signal?: AbortSignal): Promise<PluginDescriptor[]> {
    return invoke<PluginDescriptor[]>('list_plugins');
  }

  async setPluginEnabled(
    pluginId: PluginId,
    enabled: boolean,
    _signal?: AbortSignal,
  ): Promise<void> {
    await invoke(enabled ? 'enable_plugin' : 'disable_plugin', { pluginId });
  }

  renderPluginPreview(
    pluginId: PluginId,
    location: Location,
    _signal?: AbortSignal,
  ): Promise<PluginPreviewResult> {
    return invoke<PluginPreviewResult>('render_plugin_preview', {
      pluginId,
      request: { location },
    });
  }

  getPluginLogs(pluginId: PluginId, _signal?: AbortSignal): Promise<PluginLogEntry[]> {
    return invoke<PluginLogEntry[]>('get_plugin_logs', { pluginId });
  }

  getPluginIconThemeAsset(
    pluginId: PluginId,
    assetPath: string,
    _signal?: AbortSignal,
  ): Promise<string> {
    return invoke<string>('get_plugin_icon_theme_asset', { pluginId, path: assetPath });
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

  listLlmProfilePresets(_signal?: AbortSignal): Promise<LlmProfilePreset[]> {
    return invoke<LlmProfilePreset[]>('list_llm_profile_presets');
  }

  streamFileAssistantReply(
    request: FileAssistantRequest,
    onEvent: (event: FileAssistantEvent) => void,
    _signal?: AbortSignal,
  ): Promise<void> {
    const events = new Channel<FileAssistantEvent>(onEvent);
    return invoke<void>('stream_file_assistant_reply', {
      request: {
        requestId: request.requestId,
        profileId: request.profileId,
        fileName: request.fileName,
        messages: request.messages,
      },
      events,
    });
  }

  cancelFileAssistantReply(requestId: string): Promise<void> {
    return invoke<void>('cancel_file_assistant_reply', { request: { requestId } });
  }

  listChatConversations(
    workspaceId: WorkspaceId,
    _signal?: AbortSignal,
  ): Promise<ChatConversationSummary[]> {
    return invoke<ChatConversationSummary[]>('list_chat_conversations', { workspaceId });
  }

  createChatConversation(
    workspaceId: WorkspaceId,
    _signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>('create_chat_conversation', { workspaceId });
  }

  getChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    _signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>('get_chat_conversation', { workspaceId, conversationId });
  }

  renameChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    title: string,
    _signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>('rename_chat_conversation', {
      workspaceId,
      conversationId,
      request: { title },
    });
  }

  chatFiles(folder: string, _signal?: AbortSignal): Promise<ChatFiles> {
    return invoke<ChatFiles>('chat_files', { folder });
  }

  chatSkills(folder: string | undefined, _signal?: AbortSignal): Promise<readonly ChatSkill[]> {
    return invoke<ChatSkill[]>('chat_skills', { folder: folder ?? null });
  }

  listAgentCheckpoints(key: string, _signal?: AbortSignal): Promise<readonly AgentCheckpoint[]> {
    return invoke<AgentCheckpoint[]>('list_agent_checkpoints', { key });
  }

  rewindAgentFiles(
    request: RewindAgentFilesRequest,
    _signal?: AbortSignal,
  ): Promise<AgentRewindReport> {
    return invoke<AgentRewindReport>('rewind_agent_files', { request });
  }

  forkChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    _signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>('fork_chat_conversation', {
      workspaceId,
      conversationId,
      request: { keep },
    });
  }

  rewindChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    _signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return invoke<ChatConversation>('rewind_chat_conversation', {
      workspaceId,
      conversationId,
      request: { keep },
    });
  }

  deleteChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    _signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('delete_chat_conversation', { workspaceId, conversationId });
  }

  streamChatReply(
    request: ChatReplyRequest,
    onEvent: (event: ChatReplyEvent) => void,
    _signal?: AbortSignal,
  ): Promise<void> {
    const events = new Channel<ChatReplyEvent>(onEvent);
    return invoke<void>('stream_chat_reply', { request, events });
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

  generateImages(request: GenerateImagesRequest, _signal?: AbortSignal): Promise<ImageBatch> {
    return invoke<ImageBatch>('generate_images', { request });
  }

  getToolbarLayout(_signal?: AbortSignal): Promise<ToolbarLayout | undefined> {
    return invoke<ToolbarLayoutDto | null>('get_toolbar_layout').then((dto) =>
      dto === null ? undefined : toolbarLayoutFromDto(dto),
    );
  }

  saveToolbarLayout(layout: ToolbarLayout, _signal?: AbortSignal): Promise<ToolbarLayout> {
    return invoke<ToolbarLayoutDto>('save_toolbar_layout', {
      layout: toolbarLayoutToDto(layout),
    }).then(toolbarLayoutFromDto);
  }

  resetToolbarLayout(_signal?: AbortSignal): Promise<void> {
    return invoke<void>('reset_toolbar_layout');
  }

  listImagePrompts(_signal?: AbortSignal): Promise<ImagePrompt[]> {
    return invoke<ImagePrompt[]>('list_image_prompts');
  }

  saveImagePrompt(prompt: ImagePrompt, _signal?: AbortSignal): Promise<ImagePrompt> {
    return invoke<ImagePrompt>('save_image_prompt', { prompt });
  }

  deleteImagePrompt(promptId: string, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('delete_image_prompt', { promptId });
  }

  cancelImageGeneration(requestId: string): Promise<void> {
    return invoke<void>('cancel_image_generation', { request: { requestId } });
  }

  async generatedImageBytes(
    generationId: string,
    imageId: string,
    original: boolean,
    _signal?: AbortSignal,
  ): Promise<GeneratedImageBytes> {
    const stored = await invoke<GeneratedImageBytesDto>('get_generated_image_bytes', {
      generationId,
      imageId,
      original,
    });
    return { bytes: new Uint8Array(stored.bytes), mediaType: stored.mediaType };
  }

  saveGeneratedImage(
    request: SaveGeneratedImageRequest,
    _signal?: AbortSignal,
  ): Promise<SaveGeneratedImageResponse> {
    return invoke<SaveGeneratedImageResponse>('save_generated_image', { request });
  }

  discardImageBatch(generationId: string, _signal?: AbortSignal): Promise<void> {
    return invoke<void>('discard_image_batch', { request: { generationId } });
  }

  async imageGenerationProgress(
    requestId: string,
    _signal?: AbortSignal,
  ): Promise<ImageGenerationProgress | undefined> {
    const reported = await invoke<ImageGenerationProgress | null>('get_image_generation_progress', {
      requestId,
    });
    return reported ?? undefined;
  }

  listLlmProfiles(_signal?: AbortSignal): Promise<LlmProfile[]> {
    return invoke<LlmProfile[]>('list_llm_profiles');
  }

  classifyLlmEndpoint(baseUrl: string, _signal?: AbortSignal): Promise<LlmEndpointLocality> {
    return invoke<LlmEndpointLocality>('classify_llm_endpoint', { baseUrl });
  }

  listLlmRoles(_signal?: AbortSignal): Promise<LlmRoles> {
    return invoke<LlmRoles>('list_llm_roles');
  }

  setLlmRole(role: LlmRole, request: SaveLlmRoleRequest, _signal?: AbortSignal): Promise<LlmRoles> {
    return invoke<LlmRoles>('set_llm_role', { role, request });
  }

  clearLlmRole(role: LlmRole, _signal?: AbortSignal): Promise<LlmRoles> {
    return invoke<LlmRoles>('clear_llm_role', { role });
  }

  grantLlmProfileConsent(profileId: string, _signal?: AbortSignal): Promise<LlmProfile> {
    return invoke<LlmProfile>('grant_llm_profile_consent', { profileId });
  }

  createLlmProfile(request: SaveLlmProfileRequest, _signal?: AbortSignal): Promise<LlmProfile> {
    return invoke<LlmProfile>('create_llm_profile', { request });
  }

  updateLlmProfile(
    profileId: string,
    request: SaveLlmProfileRequest,
    _signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return invoke<LlmProfile>('update_llm_profile', { profileId, request });
  }

  async deleteLlmProfile(
    profileId: string,
    request: DeleteLlmProfileRequest,
    _signal?: AbortSignal,
  ): Promise<void> {
    await invoke('delete_llm_profile', { profileId, request });
  }

  cloneLlmProfile(profileId: string, _signal?: AbortSignal): Promise<LlmProfile> {
    return invoke<LlmProfile>('clone_llm_profile', { profileId });
  }

  exportLlmProfile(profileId: string, _signal?: AbortSignal): Promise<LlmProfileExport> {
    return invoke<LlmProfileExport>('export_llm_profile', { profileId });
  }

  activateLlmProfile(
    profileId: string,
    consent: boolean,
    _signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return invoke<LlmProfile>('activate_llm_profile', { profileId, consent });
  }

  testLlmProfile(profileId: string, _signal?: AbortSignal): Promise<LlmProfileTestResult> {
    return invoke<LlmProfileTestResult>('test_llm_profile', { profileId });
  }

  discoverLlmProfileModels(profileId: string, _signal?: AbortSignal): Promise<string[]> {
    return invoke<string[]>('discover_llm_profile_models', { profileId });
  }

  discoverLlmProfileDraftModels(
    request: SaveLlmProfileRequest,
    _signal?: AbortSignal,
  ): Promise<string[]> {
    return invoke<string[]>('discover_llm_profile_draft_models', { request });
  }

  discoverLlmProfileDraftModelLimits(
    request: SaveLlmProfileRequest,
    _signal?: AbortSignal,
  ): Promise<LlmModelLimits> {
    return invoke<LlmModelLimits>('discover_llm_profile_draft_model_limits', { request });
  }

  previewDocumentSummary(
    request: PreviewDocumentSummaryRequest,
    _signal?: AbortSignal,
  ): Promise<DocumentSummaryPreview> {
    return invoke<DocumentSummaryPreview>('preview_document_summary', { request });
  }

  generateDocumentSummary(
    request: GenerateDocumentSummaryRequest,
    _signal?: AbortSignal,
  ): Promise<DocumentSummary> {
    return invoke<DocumentSummary>('generate_document_summary', { request });
  }

  getDocumentSummary(
    request: GetDocumentSummaryRequest,
    _signal?: AbortSignal,
  ): Promise<DocumentSummary | null> {
    return invoke<DocumentSummary | null>('get_document_summary', { request });
  }

  getCorpusThemeStatus(
    request: GetCorpusThemeStatusRequest,
    _signal?: AbortSignal,
  ): Promise<CorpusThemeStatus> {
    return invoke<CorpusThemeStatus>('get_corpus_theme_status', { request });
  }

  analyzeCorpusThemes(
    request: AnalyzeCorpusThemesRequest,
    _signal?: AbortSignal,
  ): Promise<CorpusThemesResponse> {
    return invoke<CorpusThemesResponse>('analyze_corpus_themes', { request });
  }

  exportCorpusThemes(
    request: ExportCorpusThemesRequest,
    _signal?: AbortSignal,
  ): Promise<ExportCorpusThemesResponse> {
    return invoke<ExportCorpusThemesResponse>('export_corpus_themes', { request });
  }

  getCorpusThemeSources(
    request: GetCorpusThemeSourcesRequest,
    _signal?: AbortSignal,
  ): Promise<CorpusThemeSources> {
    return invoke<CorpusThemeSources>('get_corpus_theme_sources', { request });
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
    _signal?: AbortSignal,
  ): Promise<SavedRagConversation> {
    return invoke<SavedRagConversation>('save_rag_conversation', { request });
  }

  listSavedRagConversations(
    workspaceId: WorkspaceId,
    _signal?: AbortSignal,
  ): Promise<SavedRagConversation[]> {
    return invoke<SavedRagConversation[]>('list_saved_rag_conversations', { workspaceId });
  }

  deleteRagConversation(
    request: DeleteRagConversationRequest,
    _signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('delete_rag_conversation', { request });
  }

  resolveRagCitation(
    request: ResolveRagCitationRequest,
    _signal?: AbortSignal,
  ): Promise<ResolvedRagCitation> {
    return invoke<ResolvedRagCitation>('resolve_rag_citation', { request });
  }

  getKnowledgeCapabilities(_signal?: AbortSignal): Promise<KnowledgeCapabilities> {
    return invoke<KnowledgeCapabilities>('get_knowledge_capabilities');
  }

  listKnowledgeRoots(
    request: ListKnowledgeRootsRequest,
    _signal?: AbortSignal,
  ): Promise<KnowledgeRoot[]> {
    return invoke<KnowledgeRoot[]>('list_knowledge_roots', { request });
  }

  parseKnowledgeQuery(
    request: ParseKnowledgeQueryRequest,
    _signal?: AbortSignal,
  ): Promise<KnowledgeQueryInterpretation> {
    return invoke<KnowledgeQueryInterpretation>('parse_knowledge_query', { request });
  }

  planKnowledgeSearch(
    request: PlanKnowledgeSearchRequest,
    _signal?: AbortSignal,
  ): Promise<KnowledgeSearchPlan> {
    return invoke<KnowledgeSearchPlan>('plan_knowledge_search', { request });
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
    _signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('cancel_knowledge_search', { request });
  }

  resolveKnowledgeSource(
    request: ResolveKnowledgeSourceRequest,
    _signal?: AbortSignal,
  ): Promise<KnowledgeSourceLocation> {
    return invoke<KnowledgeSourceLocation>('resolve_knowledge_source', { request });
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
    _signal?: AbortSignal,
  ): Promise<void> {
    return invoke<void>('cancel_knowledge_answer', { request });
  }

  listConnections(_signal?: AbortSignal): Promise<Connection[]> {
    return invoke<Connection[]>('list_connections');
  }

  createConnection(request: CreateConnectionRequest, _signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('create_connection', { request });
  }

  getConnection(connectionId: ConnectionId, _signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('get_connection', { connectionId });
  }

  updateConnection(
    connectionId: ConnectionId,
    request: UpdateConnectionRequest,
    _signal?: AbortSignal,
  ): Promise<Connection> {
    return invoke<Connection>('update_connection', { connectionId, request });
  }

  async deleteConnection(connectionId: ConnectionId, _signal?: AbortSignal): Promise<void> {
    await invoke('delete_connection', { connectionId });
  }

  connectConnection(connectionId: ConnectionId, _signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('connect_connection', { connectionId });
  }

  disconnectConnection(connectionId: ConnectionId, _signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('disconnect_connection', { connectionId });
  }

  testConnection(connectionId: ConnectionId, _signal?: AbortSignal): Promise<Connection> {
    return invoke<Connection>('test_connection', { connectionId });
  }

  async beginOneDriveAuthorization(
    connectionId: ConnectionId,
    _signal?: AbortSignal,
  ): Promise<BeginOneDriveAuthorizationResponse> {
    const response = await invoke<BeginOneDriveAuthorizationResponse>(
      'begin_onedrive_authorization',
      { connectionId },
    );
    await openUrl(trustedOneDriveAuthorizationUrl(response.authorizationUrl));
    return response;
  }

  getOneDriveAuthorizationAttempt(
    attemptId: string,
    _signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return invoke<OneDriveAuthorizationAttempt>('get_onedrive_authorization_attempt', {
      attemptId,
    });
  }

  cancelOneDriveAuthorization(
    attemptId: string,
    _signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return invoke<OneDriveAuthorizationAttempt>('cancel_onedrive_authorization', { attemptId });
  }

  probeSshHostKey(connectionId: ConnectionId, _signal?: AbortSignal): Promise<HostKeyProbe> {
    return invoke<HostKeyProbe>('probe_ssh_host_key', { connectionId });
  }

  async acceptSshHostKey(
    connectionId: ConnectionId,
    fingerprint: string,
    _signal?: AbortSignal,
  ): Promise<void> {
    await invoke('accept_ssh_host_key', { connectionId, request: { fingerprint } });
  }
}
