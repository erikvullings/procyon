import type {
  AcceptSemanticInstallationOfferRequest,
  ActionDescriptor,
  ActionResult,
  AgentCheckpoint,
  AgentRewindReport,
  AnalyzeCorpusThemesRequest,
  ApplySyncPlanRequest,
  ApplySyncPlanResult,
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
  Location as FileLocation,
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
  PluginIconTheme,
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
import {
  checksumPageFromDto,
  duplicatePageFromDto,
  verificationReportFromDto,
} from '../../models/checksum';
import { syncPlanItemToDto } from '../../models/comparison';
import { entryMetadataFromDto, entrySummaryFromDto } from '../../models/entry';
import { comparisonPageFromDto, syncPlanFromDto } from '../../models/requests';
import { directorySnapshotFromDto } from '../../models/snapshot';
import type { ToolbarLayout } from '../../models/toolbar-layout';
import type { OrganizerRequest, OrganizerResponse } from '../../models/watched-folders';
import { workspaceProjectionFromDto } from '../../models/workspace';
import { SseEventStream } from '../events/sse-event-stream';
import {
  ApiError,
  desktopHostRequiredError,
  postNdjson,
  resolveBaseUrl,
  unexpectedResponseError,
} from '../fetch-mutator';
import {
  invokeAction as requestActionInvocation,
  listActions as requestActions,
  listAgentCheckpoints as requestAgentCheckpoints,
  rewindAgentFiles as requestAgentFilesRewind,
  removeApplicationDockIcon as requestApplicationDockIconRemoval,
  discoverApplicationUninstallCandidates as requestApplicationUninstallDiscovery,
  resolveArchiveEdit as requestArchiveEditResolution,
  listArchiveEdits as requestArchiveEdits,
  cacheArchivePassword as requestArchivePasswordCache,
  archiveSummary as requestArchiveSummary,
  assignFileTag as requestAssignFileTag,
  getChatConversation as requestChatConversation,
  createChatConversation as requestChatConversationCreate,
  deleteChatConversation as requestChatConversationDelete,
  forkChatConversation as requestChatConversationFork,
  renameChatConversation as requestChatConversationRename,
  rewindChatConversation as requestChatConversationRewind,
  listChatConversations as requestChatConversations,
  listChatFiles as requestChatFiles,
  cancelChatReply as requestChatReplyCancel,
  listChatSkills as requestChatSkills,
  cancelChecksums as requestChecksumCancel,
  renderChecksumFile as requestChecksumFileRender,
  saveChecksumFile as requestChecksumFileSave,
  verifyChecksumFile as requestChecksumFileVerify,
  getChecksums as requestChecksumGet,
  startChecksums as requestChecksumStart,
  closeSqliteView as requestCloseSqliteView,
  cancelComparison as requestComparisonCancel,
  getComparison as requestComparisonGet,
  startComparison as requestComparisonStart,
  resolveOperationConflict as requestConflictResolution,
  getConnection as requestConnection,
  connectConnection as requestConnectionConnect,
  createConnection as requestConnectionCreation,
  deleteConnection as requestConnectionDeletion,
  disconnectConnection as requestConnectionDisconnect,
  listConnections as requestConnections,
  testConnection as requestConnectionTest,
  updateConnection as requestConnectionUpdate,
  convertGeoText as requestConvertGeoText,
  getCorpusThemeSources as requestCorpusThemeSources,
  getCorpusThemeStatus as requestCorpusThemeStatus,
  analyzeCorpusThemes as requestCorpusThemesAnalysis,
  exportCorpusThemes as requestCorpusThemesExport,
  createFileTag as requestCreateFileTag,
  deleteFileTag as requestDeleteFileTag,
  getDiagnostics as requestDiagnostics,
  diffFiles as requestDiffFiles,
  listDirectory as requestDirectory,
  listDirectoryChildren as requestDirectoryChildren,
  cancelDiskUsage as requestDiskUsageCancel,
  scanDiskUsage as requestDiskUsageScan,
  generateDocumentSummary as requestDocumentSummaryGeneration,
  getDocumentSummary as requestDocumentSummaryGet,
  previewDocumentSummary as requestDocumentSummaryPreview,
  closeDocxPreview as requestDocxPreviewClose,
  openDocxPreview as requestDocxPreviewOpen,
  readDocxPreviewResource as requestDocxPreviewResource,
  cancelDuplicateScan as requestDuplicateScanCancel,
  getDuplicateScan as requestDuplicateScanGet,
  startDuplicateScan as requestDuplicateScanStart,
  getEntryMetadata as requestEntryMetadata,
  decideFileApproval as requestFileApprovalDecision,
  cancelFileAssistantReply as requestFileAssistantCancel,
  getFileIcon as requestFileIcon,
  getFileTags as requestFileTags,
  listFileTemplates as requestFileTemplates,
  getFinderTags as requestFinderTags,
  setFinderTags as requestFinderTagsUpdate,
  findTransferConflicts as requestFindTransferConflicts,
  calculateFolderSize as requestFolderSizeCalculation,
  forgetFolderView as requestFolderViewForget,
  recordFrontendDiagnostic as requestFrontendDiagnostic,
  updateGemmaMedia as requestGemmaMediaUpdate,
  readGeoFile as requestGeoFile,
  getFileGitHistory as requestGitFileHistory,
  getGitRepository as requestGitRepository,
  discardImageBatch as requestImageBatchDiscard,
  generatedImageBytes as requestImageBytes,
  generateImages as requestImageGeneration,
  cancelImageGeneration as requestImageGenerationCancel,
  readImageGps as requestImageGps,
  readImageMetadata as requestImageMetadata,
  imageGenerationProgress as requestImageProgress,
  deleteImagePrompt as requestImagePromptDelete,
  saveImagePrompt as requestImagePromptSave,
  listImagePrompts as requestImagePrompts,
  saveGeneratedImage as requestImageSave,
  readImageSummaries as requestImageSummaries,
  inspectAttributes as requestInspectAttributes,
  inspectSplitSet as requestInspectSplitSet,
  discardInterruptedTransfer as requestInterruptedTransferDiscard,
  restartInterruptedTransfer as requestInterruptedTransferRestart,
  listInterruptedTransfers as requestInterruptedTransfers,
  cancelKnowledgeAnswer as requestKnowledgeAnswerCancellation,
  generateKnowledgeAnswer as requestKnowledgeAnswerGeneration,
  getKnowledgeCapabilities as requestKnowledgeCapabilities,
  parseKnowledgeQuery as requestKnowledgeQueryParse,
  listKnowledgeRoots as requestKnowledgeRoots,
  cancelKnowledgeSearch as requestKnowledgeSearchCancellation,
  executeKnowledgeSearch as requestKnowledgeSearchExecution,
  planKnowledgeSearch as requestKnowledgeSearchPlan,
  resolveKnowledgeSource as requestKnowledgeSourceResolution,
  cancelLinkDoctorScan as requestLinkDoctorScanCancel,
  getLinkDoctorScan as requestLinkDoctorScanGet,
  startLinkDoctorScan as requestLinkDoctorScanStart,
  getLinkOptions as requestLinkOptions,
  findLinkReplacements as requestLinkReplacementsFind,
  listFileTags as requestListFileTags,
  chooseLlmDiscovery as requestLlmDiscoveryChoice,
  getLlmDiscoveryStatus as requestLlmDiscoveryStatus,
  classifyLlmEndpoint as requestLlmEndpointClassification,
  activateLlmProfile as requestLlmProfileActivation,
  cloneLlmProfile as requestLlmProfileClone,
  grantLlmProfileConsent as requestLlmProfileConsent,
  createLlmProfile as requestLlmProfileCreation,
  deleteLlmProfile as requestLlmProfileDeletion,
  discoverLlmProfileDraftModels as requestLlmProfileDraftModelDiscovery,
  discoverLlmProfileDraftModelLimits as requestLlmProfileDraftModelLimits,
  exportLlmProfile as requestLlmProfileExport,
  discoverLlmProfileModels as requestLlmProfileModelDiscovery,
  listLlmProfilePresets as requestLlmProfilePresets,
  listLlmProfiles as requestLlmProfiles,
  testLlmProfile as requestLlmProfileTest,
  updateLlmProfile as requestLlmProfileUpdate,
  clearLlmRole as requestLlmRoleClear,
  setLlmRole as requestLlmRoleSet,
  listLlmRoles as requestLlmRoles,
  loadEditableFile as requestLoadEditableFile,
  detectLocalLlmServers as requestLocalLlmServers,
  discardMcpSecret as requestMcpSecretDiscard,
  storeMcpSecret as requestMcpSecretStore,
  mcpServerStatus as requestMcpServerStatus,
  resolveMetadataTokens as requestMetadataTokens,
  cancelMusicDuplicateScan as requestMusicDuplicateScanCancel,
  getMusicDuplicateScan as requestMusicDuplicateScanGet,
  startMusicDuplicateScan as requestMusicDuplicateScanStart,
  navigatePane as requestNavigation,
  readNote as requestNoteRead,
  setNotesRoot as requestNotesRootSet,
  searchNotes as requestNotesSearch,
  getNotesSetup as requestNotesSetup,
  getOneDriveAuthorizationAttempt as requestOneDriveAuthorizationAttempt,
  beginOneDriveAuthorization as requestOneDriveAuthorizationBegin,
  cancelOneDriveAuthorization as requestOneDriveAuthorizationCancel,
  openSqliteView as requestOpenSqliteView,
  openStructuredView as requestOpenStructuredView,
  cancelOperation as requestOperationCancel,
  pauseOperation as requestOperationPause,
  resumeOperation as requestOperationResume,
  startOperation as requestOperationStart,
  listOperations as requestOperations,
  undoOperation as requestOperationUndo,
  setPaneActivity as requestPaneActivity,
  parseGeoText as requestParseGeoText,
  disablePlugin as requestPluginDisable,
  enablePlugin as requestPluginEnable,
  getPluginIconThemeAsset as requestPluginIconThemeAsset,
  getPluginLogs as requestPluginLogs,
  renderPluginPreview as requestPluginPreview,
  listPlugins as requestPlugins,
  closePptxPreview as requestPptxPreviewClose,
  openPptxPreview as requestPptxPreviewOpen,
  readPptxPreviewPdf as requestPptxPreviewPdf,
  previewAttributeChange as requestPreviewAttributeChange,
  previewGeoConversion as requestPreviewGeoConversion,
  previewGeoMinify as requestPreviewGeoMinify,
  querySqliteView as requestQuerySqliteView,
  resolveRagCitation as requestRagCitationResolution,
  deleteRagConversation as requestRagConversationDeletion,
  listSavedRagConversations as requestRagConversationList,
  saveRagConversation as requestRagConversationSave,
  generateRagAnswer as requestRagGeneration,
  previewRag as requestRagPreview,
  readFileRange as requestReadFileRange,
  resolveLinkTarget as requestResolveLinkTarget,
  getRuntimeCapabilities as requestRuntimeCapabilities,
  saveEditableFile as requestSaveEditableFile,
  cancelSearch as requestSearchCancel,
  searchInFile as requestSearchInFile,
  startSearch as requestSearchStart,
  resumeSemanticCleanup as requestSemanticCleanupResume,
  getSemanticComponentCapabilities as requestSemanticComponentCapabilities,
  moveSemanticComponentData as requestSemanticComponentDataMove,
  pauseSemanticComponentIndexing as requestSemanticComponentIndexingPause,
  resumeSemanticComponentIndexing as requestSemanticComponentIndexingResume,
  confirmSemanticComponentIndexRemoval as requestSemanticComponentIndexRemovalConfirmation,
  createSemanticComponentIndexRemovalPlan as requestSemanticComponentIndexRemovalPlanCreation,
  getSemanticComponentStatus as requestSemanticComponentStatus,
  installSemanticComponentWorkerPatch as requestSemanticComponentWorkerPatch,
  updateSemanticEligibilityOverrides as requestSemanticEligibilityOverridesUpdate,
  confirmSemanticEnrolment as requestSemanticEnrolmentConfirmation,
  previewSemanticEnrolment as requestSemanticEnrolmentPreview,
  confirmSemanticExclusion as requestSemanticExclusionConfirmation,
  planSemanticExclusion as requestSemanticExclusionPlan,
  getSemanticFolderStatus as requestSemanticFolderStatus,
  acceptSemanticComponentInstallationOffer as requestSemanticInstallationOfferAcceptance,
  createSemanticComponentInstallationOffer as requestSemanticInstallationOfferCreation,
  getSemanticLibraryCapabilities as requestSemanticLibraryCapabilities,
  pauseSemanticLibrary as requestSemanticLibraryPause,
  resumeSemanticLibrary as requestSemanticLibraryResume,
  getSemanticLibraryStatus as requestSemanticLibraryStatus,
  importSemanticComponentLocalModel as requestSemanticLocalModelImport,
  checkpointSemanticComponentModelMigration as requestSemanticModelMigrationCheckpoint,
  completeSemanticComponentModelMigration as requestSemanticModelMigrationCompletion,
  confirmSemanticComponentModelMigration as requestSemanticModelMigrationConfirmation,
  planSemanticComponentModelMigration as requestSemanticModelMigrationPlan,
  listSemanticComponentProfiles as requestSemanticProfiles,
  updateSemanticRootWorkspaces as requestSemanticRootWorkspacesUpdate,
  uninstallSemanticComponents as requestSemanticUninstall,
  listSemanticVocabularies as requestSemanticVocabularies,
  attachSemanticVocabulary as requestSemanticVocabularyAttachment,
  deleteSemanticVocabulary as requestSemanticVocabularyDelete,
  exportSemanticVocabulary as requestSemanticVocabularyExport,
  importSemanticVocabulary as requestSemanticVocabularyImport,
  reviewSemanticConceptCandidate as requestSemanticVocabularyReview,
  getSettings as requestSettings,
  updateSettings as requestSettingsUpdate,
  cancelSnapshotJob as requestSnapshotJobCancel,
  getSnapshotJob as requestSnapshotJobGet,
  startSnapshotJob as requestSnapshotJobStart,
  getSpotlightComment as requestSpotlightComment,
  setSpotlightComment as requestSpotlightCommentUpdate,
  acceptSshHostKey as requestSshHostKeyAcceptance,
  probeSshHostKey as requestSshHostKeyProbe,
  readStructuredJsonWindow as requestStructuredJsonWindow,
  searchStructuredRows as requestStructuredRowSearch,
  readStructuredRows as requestStructuredRows,
  closeStructuredView as requestStructuredViewClose,
  getStructuredViewStatus as requestStructuredViewStatus,
  updateStructuredView as requestStructuredViewUpdate,
  switchGitBranch as requestSwitchGitBranch,
  applySyncPlan as requestSyncPlanApply,
  generateSyncPlan as requestSyncPlanGenerate,
  getSystemLocations as requestSystemLocations,
  getThumbnail as requestThumbnail,
  getToolbarLayout as requestToolbarLayout,
  resetToolbarLayout as requestToolbarLayoutReset,
  saveToolbarLayout as requestToolbarLayoutSave,
  updateFileTag as requestUpdateFileTag,
  getVolumes as requestVolumes,
  manageWatchedFolders as requestWatchedFolders,
  getWorkspace as requestWorkspace,
  applyWorkspaceCommand as requestWorkspaceCommand,
  createWorkspace as requestWorkspaceCreation,
  deleteWorkspace as requestWorkspaceDeletion,
  openWorkspace as requestWorkspaceOpen,
  startWorkspace as requestWorkspaceStart,
  listWorkspaces as requestWorkspaces,
} from '../generated/file-manager-api';
import type { ActionDescriptorDto } from '../generated/models/actionDescriptorDto';
import type { InvokeActionRequestDtoParameters } from '../generated/models/invokeActionRequestDtoParameters';
import type { PluginIconThemeDto } from '../generated/models/pluginIconThemeDto';
import { getSessionToken } from '../session-token';
import { BrowserWindowHost, unsupportedTerminalClient } from './browser-window-host';
import type { FileManagerClient, NativeFileDrop } from './file-manager-client';
import { buildMediaUrl } from './media-url';
import { trustedOneDriveAuthorizationUrl } from './onedrive-authorization-url';
import { operationFromDto } from './operation-mapping';
import { searchScopeToDto, settingsFromDto, settingsToDto } from './settings-mapping';
import { toolbarLayoutFromDto, toolbarLayoutToDto } from './toolbar-layout-mapping';

/**
 * HTTP transport adapter, wrapping the Orval-generated client behind
 * `FileManagerClient` (spec §12). Only methods with a generated endpoint are
 * implemented; the rest throw {@link NotImplementedError} naming the backend
 * task that will add their endpoint (mirrors the stub from task 0011).
 * `RuntimeCapabilitiesDto`/`RuntimeCapabilities` are the same type (see
 * `models/runtime-capabilities.ts`), so no DTO mapping step is needed there;
 * once further endpoints land, keep any real DTO → model mapping in one
 * shared module so the Tauri/mock adapters can reuse it.
 */
export class HttpFileManagerClient implements FileManagerClient {
  readonly supportsAppUpdates = false;
  readonly supportsAppDataRemoval = false;
  readonly windowHost = new BrowserWindowHost();
  readonly terminal = unsupportedTerminalClient;
  async openExternalUrl(url: string): Promise<void> {
    const opened = globalThis.open(url, '_blank', 'noopener,noreferrer');
    if (opened === null)
      throw new ApiError(0, {
        code: 'externalLinkBlocked',
        message: 'The browser blocked the external link.',
      });
    opened.opener = null;
  }
  private readonly eventStream = new SseEventStream({ tokenProvider: getSessionToken });
  readonly connection = this.eventStream.status;

  startNativeDrag(_locations: readonly FileLocation[], _signal?: AbortSignal): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  /** A browser page cannot place file references on the OS clipboard (the server's files are
   * not the browser machine's files), so copies stay inside Procyon. */
  writeOsClipboardFiles(
    _locations: readonly FileLocation[],
    _signal?: AbortSignal,
  ): Promise<boolean> {
    return Promise.resolve(false);
  }

  readOsClipboardFiles(_signal?: AbortSignal): Promise<FileLocation[]> {
    return Promise.resolve([]);
  }

  showPlatformContextMenu(
    _locations: readonly FileLocation[],
    _signal?: AbortSignal,
  ): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  listOpenWithApplications(
    _location: FileLocation,
  ): Promise<import('./file-manager-client').OpenWithApplication[]> {
    return Promise.reject(desktopHostRequiredError());
  }

  openWithApplication(_location: FileLocation, _applicationPath: string): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  openWithAnyApplication(_location: FileLocation): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  subscribeNativeFileDrops(_listener: (drop: NativeFileDrop) => void): Promise<Unsubscribe> {
    return Promise.resolve(() => undefined);
  }

  async cacheArchivePassword(
    request: ArchiveCredentialRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestArchivePasswordCache(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('cacheArchivePassword', response.status);
    }
  }
  async listArchiveEdits(signal?: AbortSignal): Promise<ArchiveEdit[]> {
    const response = await requestArchiveEdits(signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('listArchiveEdits', response.status);
    }
    return response.data as ArchiveEdit[];
  }

  async resolveArchiveEdit(
    request: ResolveArchiveEditRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestArchiveEditResolution(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('resolveArchiveEdit', response.status);
    }
  }
  async getRuntimeCapabilities(signal?: AbortSignal): Promise<RuntimeCapabilities> {
    const response = await requestRuntimeCapabilities(
      signal !== undefined ? { signal } : undefined,
    );
    return response.data;
  }

  async getSemanticComponentCapabilities(
    signal?: AbortSignal,
  ): Promise<SemanticComponentCapabilities> {
    const response = await requestSemanticComponentCapabilities(
      signal === undefined ? undefined : { signal },
    );
    return response.data;
  }

  async getSemanticComponentStatus(signal?: AbortSignal): Promise<SemanticComponentStatus> {
    const response = await requestSemanticComponentStatus(
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getSemanticComponentStatus', response.status);
    }
    return response.data;
  }

  async listSemanticComponentProfiles(signal?: AbortSignal): Promise<SemanticModelProfile[]> {
    const response = await requestSemanticProfiles(signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('listSemanticComponentProfiles', response.status);
    }
    return response.data;
  }

  async getGemmaLibrarySetup(
    _signal?: AbortSignal,
  ): Promise<import('../../models/semantic-components').GemmaLibrarySetup | null> {
    return null;
  }

  async initializeGemmaLibrary(
    _request: import('../../models/semantic-components').InitializeGemmaLibraryRequest,
    _signal?: AbortSignal,
  ): Promise<void> {
    throw new ApiError(0, {
      code: 'desktopHostRequired',
      message: 'A Gemma library can only be initialized on the desktop host.',
    });
  }

  async createSemanticComponentInstallationOffer(
    request: CreateSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallationOffer> {
    const response = await requestSemanticInstallationOfferCreation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('createSemanticComponentInstallationOffer', response.status);
    }
    return response.data;
  }

  async acceptSemanticComponentInstallationOffer(
    request: AcceptSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallReceipt> {
    const response = await requestSemanticInstallationOfferAcceptance(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('acceptSemanticComponentInstallationOffer', response.status);
    }
    return response.data;
  }

  async pauseSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    const response = await requestSemanticComponentIndexingPause(
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('pauseSemanticComponentIndexing', response.status);
    }
  }

  async resumeSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    const response = await requestSemanticComponentIndexingResume(
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('resumeSemanticComponentIndexing', response.status);
    }
  }

  async createSemanticComponentIndexRemovalPlan(
    request: CreateSemanticIndexRemovalPlanRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalPlan> {
    const response = await requestSemanticComponentIndexRemovalPlanCreation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('createSemanticComponentIndexRemovalPlan', response.status);
    }
    return response.data;
  }

  async confirmSemanticComponentIndexRemoval(
    request: ConfirmSemanticIndexRemovalRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalReceipt> {
    const response = await requestSemanticComponentIndexRemovalConfirmation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('confirmSemanticComponentIndexRemoval', response.status);
    }
    return response.data;
  }

  async moveSemanticComponentData(
    request: MoveSemanticDataRequest,
    signal?: AbortSignal,
  ): Promise<SemanticDataMoveReceipt> {
    const response = await requestSemanticComponentDataMove(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('moveSemanticComponentData', response.status);
    }
    return response.data;
  }

  async uninstallSemanticComponents(
    request: UninstallSemanticComponentsRequest,
    signal?: AbortSignal,
  ): Promise<SemanticUninstallReceipt> {
    const response = await requestSemanticUninstall(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('uninstallSemanticComponents', response.status);
    }
    return response.data;
  }

  async installSemanticComponentWorkerPatch(
    request: InstallSemanticWorkerPatchRequest,
    signal?: AbortSignal,
  ): Promise<SemanticWorkerPatchResponse> {
    const response = await requestSemanticComponentWorkerPatch(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('installSemanticComponentWorkerPatch', response.status);
    }
    return response.data;
  }

  async importSemanticComponentLocalModel(
    request: ImportSemanticLocalModelRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    const response = await requestSemanticLocalModelImport(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('importSemanticComponentLocalModel', response.status);
    }
    return response.data;
  }

  async planSemanticComponentModelMigration(
    request: PlanSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    const response = await requestSemanticModelMigrationPlan(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('planSemanticComponentModelMigration', response.status);
    }
    return response.data;
  }

  async confirmSemanticComponentModelMigration(
    request: ConfirmSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    const response = await requestSemanticModelMigrationConfirmation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('confirmSemanticComponentModelMigration', response.status);
    }
    return response.data;
  }

  async checkpointSemanticComponentModelMigration(
    request: CheckpointSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    const response = await requestSemanticModelMigrationCheckpoint(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('checkpointSemanticComponentModelMigration', response.status);
    }
    return response.data;
  }

  async completeSemanticComponentModelMigration(
    request: CompleteSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelSelection> {
    const response = await requestSemanticModelMigrationCompletion(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('completeSemanticComponentModelMigration', response.status);
    }
    return response.data;
  }

  async getSemanticOcrStatus(signal?: AbortSignal): Promise<SemanticOcrStatus> {
    signal?.throwIfAborted();
    return {
      enabled: false,
      replaceOriginal: false,
      availability: {
        state: 'unavailable',
        reason: { code: 'hostUnavailable' },
        guidance: 'OCR remediation is available only in the desktop application.',
      },
      reportedFiles: [],
      jobs: [],
    };
  }

  setSemanticOcrConsent(_enabled: boolean, signal?: AbortSignal): Promise<SemanticOcrStatus> {
    signal?.throwIfAborted();
    return Promise.reject(desktopHostRequiredError());
  }

  setSemanticOcrReplaceOriginal(
    _enabled: boolean,
    signal?: AbortSignal,
  ): Promise<SemanticOcrStatus> {
    signal?.throwIfAborted();
    return Promise.reject(desktopHostRequiredError());
  }

  startSemanticOcrRemediation(
    _request: StartSemanticOcrRemediationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticOcrJob> {
    signal?.throwIfAborted();
    return Promise.reject(desktopHostRequiredError());
  }

  cancelSemanticOcrRemediation(_jobId: string, signal?: AbortSignal): Promise<SemanticOcrJob> {
    signal?.throwIfAborted();
    return Promise.reject(desktopHostRequiredError());
  }

  async getSemanticLibraryCapabilities(signal?: AbortSignal): Promise<SemanticLibraryCapabilities> {
    const response = await requestSemanticLibraryCapabilities(
      signal === undefined ? undefined : { signal },
    );
    return response.data;
  }

  async getSemanticLibraryStatus(signal?: AbortSignal): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticLibraryStatus(
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getSemanticLibraryStatus', response.status);
    }
    return response.data;
  }

  async updateGemmaMedia(
    request: UpdateGemmaMediaRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestGemmaMediaUpdate(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('updateGemmaMedia', response.status);
    }
    return response.data;
  }

  async listSemanticVocabularies(signal?: AbortSignal): Promise<readonly SemanticVocabulary[]> {
    const response = await requestSemanticVocabularies(
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('semanticVocabulary', response.status);
    return response.data;
  }

  async importSemanticVocabulary(
    skosJson: string,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const response = await requestSemanticVocabularyImport(
      { skosJson },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201)
      throw unexpectedResponseError('semanticVocabulary', response.status);
    return response.data;
  }

  async exportSemanticVocabulary(vocabularyId: string, signal?: AbortSignal): Promise<string> {
    const response = await requestSemanticVocabularyExport(
      { vocabularyId },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('semanticVocabulary', response.status);
    return response.data.skosJson;
  }

  async attachSemanticVocabulary(
    request: AttachSemanticVocabularyRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const response = await requestSemanticVocabularyAttachment(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('semanticVocabulary', response.status);
    return response.data;
  }

  async reviewSemanticConceptCandidate(
    request: ReviewConceptCandidateRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const response = await requestSemanticVocabularyReview(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('semanticVocabulary', response.status);
    return response.data;
  }

  async deleteSemanticVocabulary(
    vocabularyId: string,
    confirmAffected: boolean,
    signal?: AbortSignal,
  ): Promise<DeleteSemanticVocabularyImpact> {
    const response = await requestSemanticVocabularyDelete(
      { vocabularyId, confirmAffected },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('semanticVocabulary', response.status);
    return response.data;
  }

  async getSemanticFolderStatus(
    request: GetSemanticFolderStatusRequest,
    signal?: AbortSignal,
  ): Promise<SemanticFolderStatus> {
    const response = await requestSemanticFolderStatus(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getSemanticFolderStatus', response.status);
    }
    return response.data;
  }

  async previewSemanticEnrolment(
    request: PreviewSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticEnrolmentPreview> {
    const response = await requestSemanticEnrolmentPreview(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('previewSemanticEnrolment', response.status);
    }
    return response.data;
  }

  async confirmSemanticEnrolment(
    request: ConfirmSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticEnrolmentConfirmation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('confirmSemanticEnrolment', response.status);
    }
    return response.data;
  }

  async planSemanticExclusion(
    request: PlanSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticExclusionPlan> {
    const response = await requestSemanticExclusionPlan(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('planSemanticExclusion', response.status);
    }
    return response.data;
  }

  async confirmSemanticExclusion(
    request: ConfirmSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticExclusionConfirmation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('confirmSemanticExclusion', response.status);
    }
    return response.data;
  }

  async resumeSemanticCleanup(
    request: ResumeSemanticCleanupRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticCleanupResume(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('resumeSemanticCleanup', response.status);
    }
    return response.data;
  }

  async pauseSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticLibraryPause(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('pauseSemanticLibrary', response.status);
    }
    return response.data;
  }

  async resumeSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticLibraryResume(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('resumeSemanticLibrary', response.status);
    }
    return response.data;
  }

  async updateSemanticEligibilityOverrides(
    request: UpdateSemanticEligibilityOverridesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticEligibilityOverridesUpdate(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('updateSemanticEligibilityOverrides', response.status);
    }
    return response.data;
  }

  async updateSemanticRootWorkspaces(
    request: UpdateSemanticRootWorkspacesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    const response = await requestSemanticRootWorkspacesUpdate(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('updateSemanticRootWorkspaces', response.status);
    }
    return response.data;
  }

  async scanDiskUsage(request: ScanDiskUsageRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestDiskUsageScan(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 202) {
      throw unexpectedResponseError('scanDiskUsage', response.status);
    }
  }

  async cancelDiskUsage(scanId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestDiskUsageCancel(
      scanId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('cancelDiskUsage', response.status);
    }
  }

  async getDiagnostics(signal?: AbortSignal): Promise<DiagnosticsResult> {
    const response = await requestDiagnostics(signal === undefined ? undefined : { signal });
    return response.data;
  }

  async recordFrontendDiagnostic(error: FrontendDiagnostic, signal?: AbortSignal): Promise<void> {
    const response = await requestFrontendDiagnostic(
      error,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('recordFrontendDiagnostic', response.status);
    }
  }

  async getSystemLocations(signal?: AbortSignal): Promise<SystemLocation[]> {
    const response = await requestSystemLocations(signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('getSystemLocations', response.status);
    }
    return response.data.map((item) => ({
      name: item.name,
      kind: item.kind,
      location: { ...item.location },
      ...(item.providerHint == null ? {} : { providerHint: item.providerHint }),
      ...(item.protocol == null ? {} : { protocol: item.protocol }),
      ...(item.server == null ? {} : { server: item.server }),
      ...(item.share == null ? {} : { share: item.share }),
      ...(item.readOnly == null ? {} : { readOnly: item.readOnly }),
    }));
  }

  async getVolumes(signal?: AbortSignal): Promise<Volume[]> {
    const response = await requestVolumes(signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('getVolumes', response.status);
    }
    return response.data.map((item) => ({ name: item.name, location: { ...item.location } }));
  }

  // Home-directory expansion (`~` in an address bar) is a convenience for the desktop host; the
  // networked server has no notion of "the user's" home directory to report, so `~` simply isn't
  // expanded in this mode instead of guessing at a server-side path.
  async getHomeDirectory(_signal?: AbortSignal): Promise<string | undefined> {
    return undefined;
  }

  // Same reasoning as the home directory: the server's environment is not the user's.
  async expandEnvironmentPath(path: string, _signal?: AbortSignal): Promise<string> {
    return path;
  }

  async getFileIcon(
    sampleLocationUri: string,
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      const response = await requestFileIcon(
        { uri: sampleLocationUri },
        signal === undefined ? undefined : { signal },
      );
      if (response.status !== 200) return undefined;
      return new Uint8Array(await response.data.arrayBuffer());
    } catch {
      return undefined;
    }
  }

  async getThumbnail(
    locationUri: string,
    size: 'small' | 'medium' | 'large',
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      const response = await requestThumbnail(
        { uri: locationUri, size },
        signal === undefined ? undefined : { signal },
      );
      if (response.status !== 200) return undefined;
      return new Uint8Array(await response.data.arrayBuffer());
    } catch {
      return undefined;
    }
  }

  async getFinderTags(locationUri: string, signal?: AbortSignal): Promise<FinderTags | undefined> {
    try {
      const response = await requestFinderTags(
        { uri: locationUri },
        signal === undefined ? undefined : { signal },
      );
      if (response.status !== 200) return undefined;
      return response.data;
    } catch {
      return undefined;
    }
  }

  async setFinderTags(
    locationUri: string,
    tags: FinderTags,
    signal?: AbortSignal,
  ): Promise<FinderTags> {
    const response = await requestFinderTagsUpdate(
      tags,
      { uri: locationUri },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('setFinderTags', response.status);
    }
    return response.data;
  }

  async getSpotlightComment(
    locationUri: string,
    signal?: AbortSignal,
  ): Promise<SpotlightComment | undefined> {
    try {
      const response = await requestSpotlightComment(
        { uri: locationUri },
        signal === undefined ? undefined : { signal },
      );
      if (response.status !== 200) return undefined;
      return response.data;
    } catch {
      return undefined;
    }
  }

  async setSpotlightComment(
    locationUri: string,
    comment: SpotlightComment,
    signal?: AbortSignal,
  ): Promise<SpotlightComment> {
    const response = await requestSpotlightCommentUpdate(
      comment,
      { uri: locationUri },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('setSpotlightComment', response.status);
    }
    return response.data;
  }

  async getSettings(signal?: AbortSignal): Promise<Settings> {
    return settingsFromDto(
      (await requestSettings(signal === undefined ? undefined : { signal })).data,
    );
  }

  async manageWatchedFolders(request: OrganizerRequest): Promise<OrganizerResponse> {
    const response = await requestWatchedFolders(request);
    if (response.status !== 200)
      throw unexpectedResponseError('manageWatchedFolders', response.status);
    return response.data;
  }

  async getNotesSetup(signal?: AbortSignal): Promise<NotesSetup> {
    const response = await requestNotesSetup(signal === undefined ? undefined : { signal });
    if (response.status !== 200) throw unexpectedResponseError('getNotesSetup', response.status);
    return response.data;
  }

  async setNotesRoot(location: Location, signal?: AbortSignal): Promise<NotesSetup> {
    const response = await requestNotesRootSet(
      { location },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('setNotesRoot', response.status);
    return response.data;
  }

  async searchNotes(request: SearchNotesRequest, signal?: AbortSignal): Promise<NotesSearchResult> {
    const response = await requestNotesSearch(
      {
        query: request.query,
        ...(request.workspaceId === undefined ? {} : { workspaceId: request.workspaceId }),
        ...(request.limit === undefined ? {} : { limit: request.limit }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('searchNotes', response.status);
    return response.data;
  }

  async readNote(path: string, signal?: AbortSignal): Promise<Note> {
    const response = await requestNoteRead({ path }, signal === undefined ? undefined : { signal });
    if (response.status !== 200) throw unexpectedResponseError('readNote', response.status);
    return response.data;
  }

  /** Drafting follows the terminal, which only exists in the desktop host. */
  draftNote(_request: DraftNoteRequest, _signal?: AbortSignal): Promise<NoteDraft> {
    return Promise.reject(desktopHostRequiredError());
  }

  async listFileTemplates(signal?: AbortSignal): Promise<FileTemplateEntry[]> {
    const response = await requestFileTemplates(signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('listFileTemplates', response.status);
    }
    return response.data as FileTemplateEntry[];
  }

  async updateSettings(settings: Settings, signal?: AbortSignal): Promise<Settings> {
    const response = await requestSettingsUpdate(
      settingsToDto(settings),
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('updateSettings', response.status);
    }
    return settingsFromDto(response.data);
  }

  getAppVersion(_signal?: AbortSignal): Promise<undefined> {
    return Promise.resolve(undefined);
  }

  checkForAppUpdate(_signal?: AbortSignal): Promise<never> {
    return Promise.reject(desktopHostRequiredError());
  }

  removeApplicationData(): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  installAppUpdate(): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  async listWorkspaces(signal?: AbortSignal): Promise<WorkspaceSummary[]> {
    const response = await requestWorkspaces(signal === undefined ? undefined : { signal });
    return response.data;
  }

  async startWorkspace(
    workspaceId?: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const response = await requestWorkspaceStart(
      workspaceId === undefined ? undefined : { workspaceId },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('startWorkspace', response.status);
    }
    return workspaceProjectionFromDto(response.data, { redirectSessionOnlyTabs: true });
  }

  async createWorkspace(
    request: CreateWorkspaceRequest,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const response = await requestWorkspaceCreation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('createWorkspace', response.status);
    }
    return workspaceProjectionFromDto(response.data);
  }

  async getWorkspace(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection> {
    const response = await requestWorkspace(
      workspaceId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getWorkspace', response.status);
    }
    return workspaceProjectionFromDto(response.data, { redirectSessionOnlyTabs: true });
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
    await requestWorkspaceDeletion(
      workspaceId,
      expectedRevision === undefined ? undefined : { expectedRevision },
      signal === undefined ? undefined : { signal },
    );
  }

  async openWorkspace(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const response = await requestWorkspaceOpen(
      workspaceId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('openWorkspace', response.status);
    }
    return workspaceProjectionFromDto(response.data, { redirectSessionOnlyTabs: true });
  }

  async dispatchWorkspaceCommand(
    command: WorkspaceCommand,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const response = await requestWorkspaceCommand(
      command.workspaceId,
      command,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('applyWorkspaceCommand', response.status);
    }
    return workspaceProjectionFromDto(response.data);
  }

  async navigatePane(request: NavigateRequest, signal?: AbortSignal): Promise<DirectorySnapshot> {
    const response = await requestNavigation(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('navigatePane', response.status);
    }
    return directorySnapshotFromDto(response.data);
  }

  async listDirectory(
    request: ListDirectoryRequest,
    signal?: AbortSignal,
  ): Promise<DirectorySnapshot> {
    const response = await requestDirectory(request, signal !== undefined ? { signal } : undefined);
    if (response.status !== 200) {
      // Keep the backend's structured `ApplicationErrorDto` (code + message) so the UI shows the
      // localised text for known codes and the backend's own reason (e.g. "unsupported RAR
      // compression method") otherwise - the comic (.cbz/.cbr) and EPUB viewers depend on it.
      const data: unknown = response.data;
      if (typeof data === 'object' && data !== null && 'code' in data && 'message' in data) {
        throw new ApiError(response.status, data as ConstructorParameters<typeof ApiError>[1]);
      }
      throw unexpectedResponseError('listDirectory', response.status);
    }
    return directorySnapshotFromDto(response.data);
  }

  async listDirectoryChildren(
    location: FileLocation,
    showHidden: boolean,
    signal?: AbortSignal,
  ): Promise<readonly EntrySummary[]> {
    const response = await requestDirectoryChildren(
      { location, showHidden },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('listDirectoryChildren', response.status);
    }
    return response.data.map(entrySummaryFromDto);
  }

  async getEntryMetadata(
    request: EntryMetadataRequest,
    signal?: AbortSignal,
  ): Promise<EntryMetadata> {
    const response = await requestEntryMetadata(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getEntryMetadata', response.status);
    }
    return entryMetadataFromDto(response.data);
  }

  async setPaneActivity(request: SetPaneActivityRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestPaneActivity(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('setPaneActivity', response.status);
    }
  }

  async readFileRange(
    request: ReadFileRangeRequest,
    signal?: AbortSignal,
  ): Promise<FileRangeChunk> {
    const response = await requestReadFileRange(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('readFileRange', response.status);
    }
    return response.data;
  }

  async previewGeoConversion(
    locations: readonly FileLocation[],
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<GeoConversionReport[]> {
    const response = await requestPreviewGeoConversion(
      { locations: [...locations], targetFormat: format, csvWkt },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('previewGeoConversion', response.status);
    }
    return response.data.reports;
  }

  async previewGeoMinify(
    location: FileLocation,
    minify: GeoMinify,
    signal?: AbortSignal,
  ): Promise<GeoMinifyPreview> {
    const response = await requestPreviewGeoMinify(
      { location, minify },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('previewGeoMinify', response.status);
    }
    return response.data as unknown as GeoMinifyPreview;
  }

  async convertGeoText(
    text: string,
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<{ content: string; extension: string; notes: GeoMessage[] }> {
    const response = await requestConvertGeoText(
      { text, targetFormat: format, csvWkt },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('convertGeoText', response.status);
    }
    return response.data;
  }

  async parseGeoText(text: string, signal?: AbortSignal): Promise<GeoDocument> {
    const response = await requestParseGeoText(
      { text },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('parseGeoText', response.status);
    }
    return response.data as unknown as GeoDocument;
  }

  async readGeoFile(
    location: FileLocation,
    signal?: AbortSignal,
    csv?: CsvGeoOptions,
  ): Promise<GeoDocument> {
    const response = await requestGeoFile(
      { location, ...(csv === undefined ? {} : { csv }) },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('readGeoFile', response.status);
    }
    return response.data as unknown as GeoDocument;
  }

  async readImageGps(
    locations: readonly FileLocation[],
    signal?: AbortSignal,
  ): Promise<ImageGpsEntry[]> {
    const response = await requestImageGps(
      { locations: [...locations] },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('readImageGps', response.status);
    }
    return response.data.entries;
  }

  async readImageSummaries(
    locations: readonly FileLocation[],
    signal?: AbortSignal,
  ): Promise<ImageSummary[]> {
    const response = await requestImageSummaries(
      { locations: [...locations] },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('readImageSummaries', response.status);
    }
    return response.data.entries;
  }

  async readImageMetadata(location: Location, signal?: AbortSignal): Promise<ImageMetadata> {
    const response = await requestImageMetadata(
      { location },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('readImageMetadata', response.status);
    }
    return response.data;
  }

  async inspectAttributes(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectAttributesResult> {
    const response = await requestInspectAttributes(
      { sources: [...locations] },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('inspectAttributes', response.status);
    }
    return response.data;
  }

  async diffFiles(
    left: Location,
    right: Location,
    options?: FileDiffOptions,
    signal?: AbortSignal,
  ): Promise<FileDiffResult> {
    const response = await requestDiffFiles(
      {
        left,
        right,
        ignoreWhitespace: options?.ignoreWhitespace ?? false,
        ignoreCase: options?.ignoreCase ?? false,
      },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('diffFiles', response.status);
    }
    return response.data;
  }

  async inspectSplitSet(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectSplitSetResult> {
    const response = await requestInspectSplitSet(
      { locations: [...locations] },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('inspectSplitSet', response.status);
    }
    return response.data;
  }

  async previewAttributeChange(
    locations: readonly Location[],
    recursive: boolean,
    scope: AttributeScope,
    signal?: AbortSignal,
  ): Promise<AttributeChangePreview> {
    const response = await requestPreviewAttributeChange(
      { sources: [...locations], recursive, scope },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('previewAttributeChange', response.status);
    }
    return response.data;
  }

  async resolveMetadataTokens(
    request: ResolveMetadataTokensRequest,
    signal?: AbortSignal,
  ): Promise<ResolveMetadataTokensResult> {
    const response = await requestMetadataTokens(
      { locations: [...request.locations], tokens: [...request.tokens] },
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('resolveMetadataTokens', response.status);
    }
    return response.data;
  }

  mapTileUrlTemplate(): Promise<string> {
    // Built by hand: `URL` would percent-encode the {z}/{x}/{y} placeholders.
    const token = getSessionToken();
    const query =
      token !== undefined && token.length > 0 ? `?token=${encodeURIComponent(token)}` : '';
    return Promise.resolve(`${resolveBaseUrl()}/api/v1/map/tiles/{z}/{x}/{y}${query}`);
  }

  mediaUrl(location: FileLocation, _signal?: AbortSignal): Promise<string> {
    return Promise.resolve(buildMediaUrl(resolveBaseUrl(), location, getSessionToken()));
  }

  async openDocxPreview(
    request: OpenDocxPreviewRequest,
    signal?: AbortSignal,
  ): Promise<DocxPreview> {
    const response = await requestDocxPreviewOpen(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) throw unexpectedResponseError('openDocxPreview', response.status);
    return response.data;
  }

  async readDocxPreviewResource(
    request: ReadDocxPreviewResourceRequest,
    signal?: AbortSignal,
  ): Promise<DocxPreviewResource> {
    const response = await requestDocxPreviewResource(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('readDocxPreviewResource', response.status);
    return response.data;
  }

  async closeDocxPreview(request: DocxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestDocxPreviewClose(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204) throw unexpectedResponseError('closeDocxPreview', response.status);
  }

  async openPptxPreview(
    request: OpenPptxPreviewRequest,
    signal?: AbortSignal,
  ): Promise<PptxPreview> {
    const response = await requestPptxPreviewOpen(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) throw unexpectedResponseError('openPptxPreview', response.status);
    return response.data;
  }

  async readPptxPreviewPdf(
    request: ReadPptxPreviewPdfRequest,
    signal?: AbortSignal,
  ): Promise<FileRangeChunk> {
    const response = await requestPptxPreviewPdf(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('readPptxPreviewPdf', response.status);
    return response.data;
  }

  async closePptxPreview(request: PptxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestPptxPreviewClose(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204) throw unexpectedResponseError('closePptxPreview', response.status);
  }

  async openStructuredView(
    request: OpenStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    const response = await requestOpenStructuredView(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('openStructuredView', response.status);
    return response.data;
  }

  async getStructuredViewStatus(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<StructuredViewStatus> {
    const response = await requestStructuredViewStatus(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('getStructuredViewStatus', response.status);
    return response.data;
  }

  async updateStructuredView(
    request: UpdateStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    const response = await requestStructuredViewUpdate(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('updateStructuredView', response.status);
    return response.data;
  }

  async readStructuredRows(
    request: ReadStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRows> {
    const response = await requestStructuredRows(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('readStructuredRows', response.status);
    return response.data;
  }

  async readStructuredJsonWindow(
    request: ReadStructuredJsonWindowRequest,
    signal?: AbortSignal,
  ): Promise<StructuredJsonWindow> {
    const response = await requestStructuredJsonWindow(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('readStructuredJsonWindow', response.status);
    return response.data;
  }

  async searchStructuredRows(
    request: SearchStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRowSearch> {
    const response = await requestStructuredRowSearch(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200)
      throw unexpectedResponseError('searchStructuredRows', response.status);
    return response.data;
  }

  async closeStructuredView(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestStructuredViewClose(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204)
      throw unexpectedResponseError('closeStructuredView', response.status);
  }

  async openSqliteView(request: OpenSqliteViewRequest, signal?: AbortSignal): Promise<SqliteView> {
    const response = await requestOpenSqliteView(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) throw unexpectedResponseError('openSqliteView', response.status);
    return response.data;
  }

  async querySqliteView(
    request: QuerySqliteViewRequest,
    signal?: AbortSignal,
  ): Promise<SqliteQueryResult> {
    const response = await requestQuerySqliteView(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) throw unexpectedResponseError('querySqliteView', response.status);
    return response.data;
  }

  async closeSqliteView(request: SqliteViewSessionRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestCloseSqliteView(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204) throw unexpectedResponseError('closeSqliteView', response.status);
  }

  async loadEditableFile(
    request: LoadEditableFileRequest,
    signal?: AbortSignal,
  ): Promise<EditableFile> {
    const response = await requestLoadEditableFile(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) throw unexpectedResponseError('loadEditableFile', response.status);
    return response.data;
  }

  async saveEditableFile(
    request: SaveEditableFileRequest,
    signal?: AbortSignal,
  ): Promise<EditableFileSave> {
    const response = await requestSaveEditableFile(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) throw unexpectedResponseError('saveEditableFile', response.status);
    return response.data;
  }

  async searchInFile(
    request: SearchInFileRequest,
    signal?: AbortSignal,
  ): Promise<SearchInFileResult> {
    const response = await requestSearchInFile(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('searchInFile', response.status);
    }
    return response.data;
  }

  async calculateFolderSize(
    request: CalculateFolderSizeRequest,
    signal?: AbortSignal,
  ): Promise<CalculateFolderSizeResult> {
    const response = await requestFolderSizeCalculation(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('calculateFolderSize', response.status);
    }
    return response.data;
  }

  async archiveSummary(
    request: ArchiveSummaryRequest,
    signal?: AbortSignal,
  ): Promise<ArchiveSummaryResult> {
    const response = await requestArchiveSummary(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('archiveSummary', response.status);
    }
    return response.data;
  }

  async discoverApplicationUninstallCandidates(
    request: DiscoverApplicationUninstallCandidatesRequest,
    signal?: AbortSignal,
  ): Promise<DiscoverApplicationUninstallCandidatesResult> {
    const response = await requestApplicationUninstallDiscovery(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('discoverApplicationUninstallCandidates', response.status);
    }
    return response.data;
  }

  async removeApplicationDockIcon(
    request: RemoveApplicationDockIconRequest,
    signal?: AbortSignal,
  ): Promise<RemoveApplicationDockIconResult> {
    const response = await requestApplicationDockIconRemoval(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('removeApplicationDockIcon', response.status);
    }
    return response.data;
  }

  async gitFileHistory(
    request: GitFileHistoryRequest,
    signal?: AbortSignal,
  ): Promise<GitFileHistoryResult> {
    const response = await requestGitFileHistory(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('gitFileHistory', response.status);
    }
    return response.data;
  }

  async gitRepository(
    request: GitRepositoryRequest,
    signal?: AbortSignal,
  ): Promise<GitRepositoryResult> {
    const response = await requestGitRepository(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('gitRepository', response.status);
    }
    return response.data;
  }

  async fileTags(request: FileTagsRequest, signal?: AbortSignal): Promise<FileTagsResult> {
    const response = await requestFileTags(request, signal !== undefined ? { signal } : undefined);
    if (response.status !== 200) {
      throw unexpectedResponseError('fileTags', response.status);
    }
    return response.data;
  }

  async assignFileTag(request: AssignFileTagRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestAssignFileTag(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('assignFileTag', response.status);
    }
  }

  async listFileTags(signal?: AbortSignal): Promise<ListFileTagsResult> {
    const response = await requestListFileTags(signal !== undefined ? { signal } : undefined);
    if (response.status !== 200) {
      throw unexpectedResponseError('listFileTags', response.status);
    }
    return response.data;
  }

  async createFileTag(request: CreateFileTagRequest, signal?: AbortSignal): Promise<FileTag> {
    const response = await requestCreateFileTag(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('createFileTag', response.status);
    }
    return response.data;
  }

  async updateFileTag(request: UpdateFileTagRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestUpdateFileTag(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('updateFileTag', response.status);
    }
  }

  async deleteFileTag(request: DeleteFileTagRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestDeleteFileTag(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('deleteFileTag', response.status);
    }
  }

  async switchGitBranch(
    request: SwitchGitBranchRequest,
    signal?: AbortSignal,
  ): Promise<SwitchGitBranchResult> {
    const response = await requestSwitchGitBranch(
      request,
      signal !== undefined ? { signal } : undefined,
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('switchGitBranch', response.status);
    }
    return response.data;
  }

  async startOperation(request: StartOperationRequest, signal?: AbortSignal): Promise<Operation> {
    const { destinations, archiveCompressionLevel, ...rest } = request;
    const response = await requestOperationStart(
      {
        ...rest,
        sources: [...rest.sources],
        ...(destinations === undefined ? {} : { destinations: [...destinations] }),
        ...(archiveCompressionLevel === undefined ? {} : { archiveCompressionLevel }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startOperation', response.status);
    }
    return operationFromDto(response.data);
  }

  async getLinkOptions(request: LinkOptionsRequest, signal?: AbortSignal): Promise<LinkOptions> {
    const response = await requestLinkOptions(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getLinkOptions', response.status);
    }
    return response.data;
  }

  async findTransferConflicts(
    sources: readonly FileLocation[],
    destination: FileLocation,
    signal?: AbortSignal,
  ): Promise<TransferConflicts> {
    const response = await requestFindTransferConflicts(
      { sources: [...sources], destination },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('findTransferConflicts', response.status);
    }
    return response.data;
  }

  async resolveLinkTarget(location: FileLocation, signal?: AbortSignal): Promise<EntrySummary> {
    const response = await requestResolveLinkTarget(
      { location },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('resolveLinkTarget', response.status);
    }
    return entrySummaryFromDto(response.data);
  }

  async listOperations(signal?: AbortSignal): Promise<Operation[]> {
    const response = await requestOperations(
      undefined,
      signal === undefined ? undefined : { signal },
    );
    return response.data.operations.map(operationFromDto);
  }

  async listInterruptedTransfers(signal?: AbortSignal): Promise<InterruptedTransfers> {
    const response = await requestInterruptedTransfers(
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('listInterruptedTransfers', response.status);
    }
    return response.data;
  }

  async restartInterruptedTransfer(
    operationId: OperationId,
    options?: { readonly resume?: boolean },
    signal?: AbortSignal,
  ): Promise<Operation> {
    const response = await requestInterruptedTransferRestart(
      operationId,
      options?.resume === true ? { resume: true } : undefined,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('restartInterruptedTransfer', response.status);
    }
    return operationFromDto(response.data);
  }

  async discardInterruptedTransfer(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    const response = await requestInterruptedTransferDiscard(
      operationId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('discardInterruptedTransfer', response.status);
    }
  }

  async cancelOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    const response = await requestOperationCancel(
      operationId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('cancelOperation', response.status);
  }

  async undoOperation(operationId: OperationId, signal?: AbortSignal): Promise<Operation> {
    const response = await requestOperationUndo(
      operationId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) throw unexpectedResponseError('undoOperation', response.status);
    return operationFromDto(response.data);
  }

  async pauseOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    const response = await requestOperationPause(
      operationId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('pauseOperation', response.status);
  }

  async resumeOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    const response = await requestOperationResume(
      operationId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('resumeOperation', response.status);
  }

  async resolveConflict(request: ResolveConflictRequest, signal?: AbortSignal): Promise<void> {
    const response = await requestConflictResolution(
      request.operationId,
      { resolution: request.resolution, applyToAllSimilar: request.applyToAllSimilar },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('resolveConflict', response.status);
  }

  async startSearch(request: StartSearchRequest, signal?: AbortSignal): Promise<StartSearchResult> {
    const response = await requestSearchStart(
      {
        query: request.query,
        ...(request.contentQuery === undefined ? {} : { contentQuery: request.contentQuery }),
        ...(request.contentRegex === undefined ? {} : { contentRegex: request.contentRegex }),
        ...(request.contentCaseSensitive === undefined
          ? {}
          : { contentCaseSensitive: request.contentCaseSensitive }),
        ...(request.contentWholeWord === undefined
          ? {}
          : { contentWholeWord: request.contentWholeWord }),
        ...(request.recurse === undefined ? {} : { recurse: request.recurse }),
        ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
        roots: [...request.roots],
        ...(request.structuredQuery === undefined
          ? {}
          : {
              structuredQuery: {
                ...request.structuredQuery,
                scope: searchScopeToDto(request.structuredQuery.scope),
                entryKinds: [...request.structuredQuery.entryKinds],
                mimeTypes: [...request.structuredQuery.mimeTypes],
                gitStatuses: [...request.structuredQuery.gitStatuses],
                tags: [...request.structuredQuery.tags],
                metadata: { ...request.structuredQuery.metadata },
                ...(request.structuredQuery.semantic === undefined
                  ? {}
                  : {
                      semantic: {
                        ...request.structuredQuery.semantic,
                        enrolledRootIds: [...request.structuredQuery.semantic.enrolledRootIds],
                      },
                    }),
                ...(request.structuredQuery.concept === undefined
                  ? {}
                  : {
                      concept: {
                        ...request.structuredQuery.concept,
                        enrolledRootIds: [...request.structuredQuery.concept.enrolledRootIds],
                      },
                    }),
              },
            }),
        workspaceId: request.workspaceId,
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startSearch', response.status);
    }
    return {
      searchId: response.data.searchId,
      location: response.data.location,
      limitations: response.data.limitations,
      executionMode: response.data.executionMode,
      ...(response.data.semanticResults === undefined || response.data.semanticResults.length === 0
        ? {}
        : { semanticResults: response.data.semanticResults }),
      ...(response.data.semanticCoverage == null
        ? {}
        : { semanticCoverage: response.data.semanticCoverage }),
    };
  }

  async cancelSearch(searchId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestSearchCancel(
      searchId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('cancelSearch', response.status);
  }

  async startComparison(
    request: StartComparisonRequest,
    signal?: AbortSignal,
  ): Promise<StartComparisonResult> {
    const response = await requestComparisonStart(
      {
        workspaceId: request.workspaceId,
        left: request.left,
        right: request.right,
        criteria: request.criteria,
        ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startComparison', response.status);
    }
    return { comparisonId: response.data.comparisonId };
  }

  async getComparison(
    comparisonId: string,
    options?: { offset?: number; limit?: number; differencesOnly?: boolean },
    signal?: AbortSignal,
  ): Promise<ComparisonPage> {
    const response = await requestComparisonGet(
      comparisonId,
      {
        ...(options?.offset === undefined ? {} : { offset: options.offset }),
        ...(options?.limit === undefined ? {} : { limit: options.limit }),
        ...(options?.differencesOnly === undefined
          ? {}
          : { differencesOnly: options.differencesOnly }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getComparison', response.status);
    }
    return comparisonPageFromDto(response.data);
  }

  async cancelComparison(comparisonId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestComparisonCancel(
      comparisonId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('cancelComparison', response.status);
  }

  async startChecksums(
    request: StartChecksumRequest,
    signal?: AbortSignal,
  ): Promise<StartChecksumResult> {
    const response = await requestChecksumStart(
      {
        workspaceId: request.workspaceId,
        entries: request.entries,
        algorithms: request.algorithms,
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startChecksums', response.status);
    }
    return { jobId: response.data.jobId };
  }

  async getChecksums(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<ChecksumPage> {
    const response = await requestChecksumGet(
      jobId,
      {
        ...(options?.offset === undefined ? {} : { offset: options.offset }),
        ...(options?.limit === undefined ? {} : { limit: options.limit }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getChecksums', response.status);
    }
    return checksumPageFromDto(response.data);
  }

  async cancelChecksums(jobId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestChecksumCancel(
      jobId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('cancelChecksums', response.status);
  }

  async renderChecksumFile(
    jobId: string,
    algorithm: ChecksumAlgorithm,
    signal?: AbortSignal,
  ): Promise<ChecksumFile> {
    const response = await requestChecksumFileRender(
      jobId,
      { algorithm },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('renderChecksumFile', response.status);
    }
    return { suggestedName: response.data.suggestedName, content: response.data.content };
  }

  async saveChecksumFile(
    jobId: string,
    request: SaveChecksumFileRequest,
    signal?: AbortSignal,
  ): Promise<SavedChecksumFile> {
    const response = await requestChecksumFileSave(
      jobId,
      {
        destination: request.destination,
        algorithm: request.algorithm,
        ...(request.overwrite === undefined ? {} : { overwrite: request.overwrite }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('saveChecksumFile', response.status);
    }
    return { location: response.data.location, bytesWritten: response.data.bytesWritten };
  }

  async verifyChecksumFile(
    jobId: string,
    content: string,
    signal?: AbortSignal,
  ): Promise<VerificationReport> {
    const response = await requestChecksumFileVerify(
      jobId,
      { content },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('verifyChecksumFile', response.status);
    }
    return verificationReportFromDto(response.data);
  }

  async startDuplicateScan(
    request: StartDuplicateScanRequest,
    signal?: AbortSignal,
  ): Promise<StartDuplicateScanResult> {
    const response = await requestDuplicateScanStart(
      {
        workspaceId: request.workspaceId,
        roots: request.roots,
        ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
        ...(request.includeEmptyFiles === undefined
          ? {}
          : { includeEmptyFiles: request.includeEmptyFiles }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startDuplicateScan', response.status);
    }
    return { scanId: response.data.scanId };
  }

  async getDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<DuplicatePage> {
    const response = await requestDuplicateScanGet(
      scanId,
      {
        ...(options?.offset === undefined ? {} : { offset: options.offset }),
        ...(options?.limit === undefined ? {} : { limit: options.limit }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getDuplicateScan', response.status);
    }
    return duplicatePageFromDto(response.data);
  }

  async cancelDuplicateScan(scanId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestDuplicateScanCancel(
      scanId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204)
      throw unexpectedResponseError('cancelDuplicateScan', response.status);
  }

  async startMusicDuplicateScan(
    request: StartMusicDuplicateScanRequest,
    signal?: AbortSignal,
  ): Promise<StartMusicDuplicateScanResult> {
    const response = await requestMusicDuplicateScanStart(
      {
        roots: [...request.roots],
        ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startMusicDuplicateScan', response.status);
    }
    return { scanId: response.data.scanId };
  }

  async getMusicDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<MusicDuplicatePage> {
    const response = await requestMusicDuplicateScanGet(
      scanId,
      {
        ...(options?.offset === undefined ? {} : { offset: options.offset }),
        ...(options?.limit === undefined ? {} : { limit: options.limit }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getMusicDuplicateScan', response.status);
    }
    return response.data;
  }

  async cancelMusicDuplicateScan(scanId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestMusicDuplicateScanCancel(
      scanId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('cancelMusicDuplicateScan', response.status);
    }
  }

  async forgetFolderView(location: FileLocation, signal?: AbortSignal): Promise<void> {
    const response = await requestFolderViewForget(
      { location },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('forgetFolderView', response.status);
    }
  }

  async startSnapshotJob(
    request: StartSnapshotJobRequest,
    signal?: AbortSignal,
  ): Promise<StartSnapshotJobResult> {
    const response = await requestSnapshotJobStart(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startSnapshotJob', response.status);
    }
    return { jobId: response.data.jobId };
  }

  async getSnapshotJob(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<SnapshotJobPage> {
    const response = await requestSnapshotJobGet(
      jobId,
      {
        ...(options?.offset === undefined ? {} : { offset: options.offset }),
        ...(options?.limit === undefined ? {} : { limit: options.limit }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getSnapshotJob', response.status);
    }
    return response.data;
  }

  async cancelSnapshotJob(jobId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestSnapshotJobCancel(
      jobId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('cancelSnapshotJob', response.status);
    }
  }

  async startLinkDoctorScan(
    request: StartLinkDoctorScanRequest,
    signal?: AbortSignal,
  ): Promise<StartLinkDoctorScanResult> {
    const response = await requestLinkDoctorScanStart(
      {
        roots: [...request.roots],
        ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('startLinkDoctorScan', response.status);
    }
    return { scanId: response.data.scanId };
  }

  async getLinkDoctorScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<LinkDoctorPage> {
    const response = await requestLinkDoctorScanGet(
      scanId,
      {
        ...(options?.offset === undefined ? {} : { offset: options.offset }),
        ...(options?.limit === undefined ? {} : { limit: options.limit }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getLinkDoctorScan', response.status);
    }
    return response.data;
  }

  async cancelLinkDoctorScan(scanId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestLinkDoctorScanCancel(
      scanId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('cancelLinkDoctorScan', response.status);
    }
  }

  async findLinkReplacements(
    request: FindLinkReplacementsRequest,
    signal?: AbortSignal,
  ): Promise<FindLinkReplacementsResult> {
    const response = await requestLinkReplacementsFind(
      { ...request, roots: [...request.roots] },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('findLinkReplacements', response.status);
    }
    return response.data;
  }

  async generateSyncPlan(
    comparisonId: string,
    request: GenerateSyncPlanRequest,
    signal?: AbortSignal,
  ): Promise<SyncPlan> {
    const response = await requestSyncPlanGenerate(
      comparisonId,
      {
        mode: request.mode,
        include: [...(request.include ?? [])],
        exclude: [...(request.exclude ?? [])],
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('generateSyncPlan', response.status);
    }
    return syncPlanFromDto(response.data);
  }

  async applySyncPlan(
    comparisonId: string,
    request: ApplySyncPlanRequest,
    signal?: AbortSignal,
  ): Promise<ApplySyncPlanResult> {
    const response = await requestSyncPlanApply(
      comparisonId,
      {
        items: request.items.map(syncPlanItemToDto),
        ...(request.conflictPolicy === undefined ? {} : { conflictPolicy: request.conflictPolicy }),
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) {
      throw unexpectedResponseError('applySyncPlan', response.status);
    }
    return { operationIds: response.data.operationIds as OperationId[] };
  }

  listActions(signal?: AbortSignal): Promise<ActionDescriptor[]> {
    return requestActions(signal === undefined ? undefined : { signal }).then((response) =>
      response.data.map(actionFromDto),
    );
  }

  openPluginPanel(
    _pluginId: PluginId,
    _actionId: string,
    _location: FileLocation,
    _bounds: import('./file-manager-client').PluginPanelBounds,
    _theme: 'light' | 'dark',
  ): Promise<string> {
    return Promise.reject(desktopHostRequiredError());
  }

  updatePluginPanelBounds(): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  setPluginPanelVisible(): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  setPluginPanelTheme(): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  closePluginPanel(): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  async invokeAction(request: InvokeActionRequest, signal?: AbortSignal): Promise<ActionResult> {
    const response = await requestActionInvocation(
      request.actionId,
      {
        parameters: (request.parameters ?? null) as InvokeActionRequestDtoParameters,
        context: request.context,
      },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('invokeAction', response.status);
    }
    return {
      actionId: response.data.actionId,
      invoked: response.data.invoked,
      ...(response.data.operationId == null ? {} : { operationId: response.data.operationId }),
    };
  }

  async listPlugins(signal?: AbortSignal): Promise<PluginDescriptor[]> {
    const response = await requestPlugins(signal === undefined ? undefined : { signal });
    if (response.status !== 200) throw unexpectedResponseError('listPlugins', response.status);
    return response.data.map((plugin) => ({
      id: plugin.id,
      name: plugin.name,
      version: plugin.version,
      description: plugin.description,
      enabled: plugin.enabled,
      ...(plugin.diagnostic == null ? {} : { diagnostic: plugin.diagnostic }),
      ...(plugin.columns === undefined ? {} : { columns: plugin.columns }),
      ...(plugin.iconTheme == null ? {} : { iconTheme: pluginIconThemeFromDto(plugin.iconTheme) }),
      ...(plugin.spaPanel == null ? {} : { spaPanel: plugin.spaPanel }),
      ...(plugin.preview == null ? {} : { preview: plugin.preview }),
      permissions: {
        selectedEntryMetadata: plugin.permissions.selectedEntryMetadata,
        selectedEntryContentRead: plugin.permissions.selectedEntryContentRead,
        selectedEntryContentWrite: plugin.permissions.selectedEntryContentWrite,
        filesystemRead: plugin.permissions.filesystemRead,
        filesystemWrite: plugin.permissions.filesystemWrite,
        clipboardRead: plugin.permissions.clipboardRead,
        clipboardWrite: plugin.permissions.clipboardWrite,
        network: plugin.permissions.network,
        processSpawn: plugin.permissions.processSpawn,
        notifications: plugin.permissions.notifications,
        settingsStorage: plugin.permissions.settingsStorage,
      },
    }));
  }

  async setPluginEnabled(
    pluginId: PluginId,
    enabled: boolean,
    signal?: AbortSignal,
  ): Promise<void> {
    const options = signal === undefined ? undefined : { signal };
    const response = enabled
      ? await requestPluginEnable(pluginId, options)
      : await requestPluginDisable(pluginId, options);
    if (response.status !== 204) throw unexpectedResponseError('setPluginEnabled', response.status);
  }

  async getPluginLogs(pluginId: PluginId, signal?: AbortSignal): Promise<PluginLogEntry[]> {
    const response = await requestPluginLogs(
      pluginId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('getPluginLogs', response.status);
    return response.data.map((entry) => ({ message: entry.message }));
  }

  async renderPluginPreview(
    pluginId: PluginId,
    location: Location,
    signal?: AbortSignal,
  ): Promise<PluginPreviewResult> {
    const response = await requestPluginPreview(
      pluginId,
      { location },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('renderPluginPreview', response.status);
    return response.data;
  }

  async getPluginIconThemeAsset(
    pluginId: PluginId,
    assetPath: string,
    signal?: AbortSignal,
  ): Promise<string> {
    const response = await requestPluginIconThemeAsset(
      pluginId,
      { path: assetPath },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('getPluginIconThemeAsset', response.status);
    return response.data;
  }

  async subscribe(listener: (event: BackendEvent) => void): Promise<Unsubscribe> {
    const unsubscribe = this.eventStream.listeners.subscribe(listener);
    await this.eventStream.connect();
    return unsubscribe;
  }

  onResynchronise(listener: () => void): Unsubscribe {
    return this.eventStream.resynchronise.subscribe(listener);
  }

  disconnect(): void {
    this.eventStream.close();
  }

  async getLlmDiscoveryStatus(signal?: AbortSignal): Promise<LlmDiscoveryStatus> {
    const response = await requestLlmDiscoveryStatus(signal === undefined ? undefined : { signal });
    if (response.status !== 200)
      throw unexpectedResponseError('getLlmDiscoveryStatus', response.status);
    return response.data;
  }

  async detectLocalLlmServers(signal?: AbortSignal): Promise<DetectedLlmServer[]> {
    const response = await requestLocalLlmServers(signal === undefined ? undefined : { signal });
    if (response.status !== 200)
      throw unexpectedResponseError('detectLocalLlmServers', response.status);
    return response.data;
  }

  async chooseLlmDiscovery(choice: LlmDiscoveryChoice, signal?: AbortSignal): Promise<void> {
    const response = await requestLlmDiscoveryChoice(
      choice,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204)
      throw unexpectedResponseError('chooseLlmDiscovery', response.status);
  }

  async listLlmProfilePresets(signal?: AbortSignal): Promise<LlmProfilePreset[]> {
    const response = await requestLlmProfilePresets(signal === undefined ? undefined : { signal });
    if (response.status !== 200)
      throw unexpectedResponseError('listLlmProfilePresets', response.status);
    return response.data;
  }

  async streamFileAssistantReply(
    request: FileAssistantRequest,
    onEvent: (event: FileAssistantEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    await postNdjson<FileAssistantEvent>(
      '/api/v1/file-assistant/reply/stream',
      {
        requestId: request.requestId,
        profileId: request.profileId,
        fileName: request.fileName,
        messages: request.messages.map((message) => ({
          role: message.role,
          content: message.content,
        })),
      },
      onEvent,
      signal,
    );
  }

  async cancelFileAssistantReply(requestId: string): Promise<void> {
    await requestFileAssistantCancel({ requestId });
  }

  async listChatConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversationSummary[]> {
    const response = await requestChatConversations(
      workspaceId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('listChatConversations', response.status);
    }
    return response.data;
  }

  async createChatConversation(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    const response = await requestChatConversationCreate(
      workspaceId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('createChatConversation', response.status);
    }
    return response.data;
  }

  async getChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    const response = await requestChatConversation(
      workspaceId,
      conversationId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getChatConversation', response.status);
    }
    return response.data;
  }

  async renameChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    title: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    const response = await requestChatConversationRename(
      workspaceId,
      conversationId,
      { title },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('renameChatConversation', response.status);
    }
    return response.data;
  }

  async chatFiles(folder: string, signal?: AbortSignal): Promise<ChatFiles> {
    const response = await requestChatFiles(
      { folder },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('chatFiles', response.status);
    }
    return response.data;
  }

  async chatSkills(
    folder: string | undefined,
    signal?: AbortSignal,
  ): Promise<readonly ChatSkill[]> {
    const response = await requestChatSkills(
      folder === undefined ? {} : { folder },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('chatSkills', response.status);
    }
    return response.data;
  }

  async listAgentCheckpoints(
    key: string,
    signal?: AbortSignal,
  ): Promise<readonly AgentCheckpoint[]> {
    const response = await requestAgentCheckpoints(
      { key },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('listAgentCheckpoints', response.status);
    }
    return response.data;
  }

  async rewindAgentFiles(
    request: RewindAgentFilesRequest,
    signal?: AbortSignal,
  ): Promise<AgentRewindReport> {
    const response = await requestAgentFilesRewind(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('rewindAgentFiles', response.status);
    }
    return response.data;
  }

  async forkChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    const response = await requestChatConversationFork(
      workspaceId,
      conversationId,
      { keep },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('forkChatConversation', response.status);
    }
    return response.data;
  }

  async rewindChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    const response = await requestChatConversationRewind(
      workspaceId,
      conversationId,
      { keep },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('rewindChatConversation', response.status);
    }
    return response.data;
  }

  async deleteChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestChatConversationDelete(
      workspaceId,
      conversationId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('deleteChatConversation', response.status);
    }
  }

  async streamChatReply(
    request: ChatReplyRequest,
    onEvent: (event: ChatReplyEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    await postNdjson<ChatReplyEvent>(
      '/api/v1/chat/reply/stream',
      {
        requestId: request.requestId,
        workspaceId: request.workspaceId,
        conversationId: request.conversationId,
        content: request.content,
        context: request.context,
        images: request.images,
        retry: request.retry,
        toolsFolder: request.toolsFolder,
      },
      onEvent,
      signal,
    );
  }

  async cancelChatReply(requestId: string): Promise<void> {
    await requestChatReplyCancel({ requestId });
  }

  async decideFileApproval(answer: FileApprovalAnswer): Promise<boolean> {
    const response = await requestFileApprovalDecision(answer);
    return response.status === 204;
  }

  async mcpServerStatus(): Promise<McpServerStatus[]> {
    const response = await requestMcpServerStatus();
    if (response.status !== 200) {
      throw unexpectedResponseError('mcpServerStatus', response.status);
    }
    return response.data;
  }

  async discardMcpSecret(secret: string): Promise<boolean> {
    const response = await requestMcpSecretDiscard(secret);
    return response.status === 204;
  }

  async storeMcpSecret(label: string, value: string): Promise<string> {
    const response = await requestMcpSecretStore({ label, value });
    if (response.status !== 200) {
      throw unexpectedResponseError('storeMcpSecret', response.status);
    }
    return response.data.secret;
  }

  async generateImages(request: GenerateImagesRequest, signal?: AbortSignal): Promise<ImageBatch> {
    const response = await requestImageGeneration(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('generateImages', response.status);
    }
    return response.data;
  }

  async imageGenerationProgress(
    requestId: string,
    signal?: AbortSignal,
  ): Promise<ImageGenerationProgress | undefined> {
    const response = await requestImageProgress(
      { request_id: requestId },
      signal === undefined ? undefined : { signal },
    );
    // Nothing has been reported yet: the endpoint answered 204 and says no more than that.
    if (response.status === 204) return undefined;
    return response.data;
  }

  async listImagePrompts(signal?: AbortSignal): Promise<ImagePrompt[]> {
    const response = await requestImagePrompts(signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('listImagePrompts', response.status);
    }
    return response.data;
  }

  async saveImagePrompt(prompt: ImagePrompt, signal?: AbortSignal): Promise<ImagePrompt> {
    const response = await requestImagePromptSave(
      prompt,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('saveImagePrompt', response.status);
    }
    return response.data;
  }

  async deleteImagePrompt(promptId: string, signal?: AbortSignal): Promise<void> {
    await requestImagePromptDelete(promptId, signal === undefined ? undefined : { signal });
  }

  async getToolbarLayout(signal?: AbortSignal): Promise<ToolbarLayout | undefined> {
    const response = await requestToolbarLayout(signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('getToolbarLayout', response.status);
    }
    return response.data === null ? undefined : toolbarLayoutFromDto(response.data);
  }

  async saveToolbarLayout(layout: ToolbarLayout, signal?: AbortSignal): Promise<ToolbarLayout> {
    const response = await requestToolbarLayoutSave(
      toolbarLayoutToDto(layout),
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('saveToolbarLayout', response.status);
    }
    return toolbarLayoutFromDto(response.data);
  }

  async resetToolbarLayout(signal?: AbortSignal): Promise<void> {
    await requestToolbarLayoutReset(signal === undefined ? undefined : { signal });
  }

  async cancelImageGeneration(requestId: string): Promise<void> {
    await requestImageGenerationCancel({ requestId });
  }

  async generatedImageBytes(
    generationId: string,
    imageId: string,
    original: boolean,
    signal?: AbortSignal,
  ): Promise<GeneratedImageBytes> {
    const response = await requestImageBytes(
      { generation_id: generationId, image_id: imageId, original },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('generatedImageBytes', response.status);
    }
    return {
      bytes: new Uint8Array(await response.data.arrayBuffer()),
      mediaType: response.headers.get('content-type') ?? 'application/octet-stream',
    };
  }

  async saveGeneratedImage(
    request: SaveGeneratedImageRequest,
    signal?: AbortSignal,
  ): Promise<SaveGeneratedImageResponse> {
    const response = await requestImageSave(request, signal === undefined ? undefined : { signal });
    if (response.status !== 200) {
      throw unexpectedResponseError('saveGeneratedImage', response.status);
    }
    return response.data;
  }

  async discardImageBatch(generationId: string, signal?: AbortSignal): Promise<void> {
    const response = await requestImageBatchDiscard(
      { generationId },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) {
      throw unexpectedResponseError('discardImageBatch', response.status);
    }
  }

  async listLlmProfiles(signal?: AbortSignal): Promise<LlmProfile[]> {
    const response = await requestLlmProfiles(signal === undefined ? undefined : { signal });
    if (response.status !== 200) throw unexpectedResponseError('listLlmProfiles', response.status);
    return response.data;
  }

  async createLlmProfile(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    const response = await requestLlmProfileCreation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) throw unexpectedResponseError('createLlmProfile', response.status);
    return response.data;
  }

  async updateLlmProfile(
    profileId: string,
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    const response = await requestLlmProfileUpdate(
      profileId,
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('updateLlmProfile', response.status);
    return response.data;
  }

  async deleteLlmProfile(
    profileId: string,
    request: DeleteLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestLlmProfileDeletion(
      profileId,
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('deleteLlmProfile', response.status);
  }

  async cloneLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    const response = await requestLlmProfileClone(
      profileId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) throw unexpectedResponseError('cloneLlmProfile', response.status);
    return response.data;
  }

  async exportLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileExport> {
    const response = await requestLlmProfileExport(
      profileId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('exportLlmProfile', response.status);
    return response.data;
  }

  async classifyLlmEndpoint(baseUrl: string, signal?: AbortSignal): Promise<LlmEndpointLocality> {
    const response = await requestLlmEndpointClassification(
      { baseUrl },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('classifyLlmEndpoint', response.status);
    return response.data;
  }

  async listLlmRoles(signal?: AbortSignal): Promise<LlmRoles> {
    const response = await requestLlmRoles(signal === undefined ? undefined : { signal });
    if (response.status !== 200) throw unexpectedResponseError('listLlmRoles', response.status);
    return response.data;
  }

  async setLlmRole(
    role: LlmRole,
    request: SaveLlmRoleRequest,
    signal?: AbortSignal,
  ): Promise<LlmRoles> {
    const response = await requestLlmRoleSet(
      role,
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('setLlmRole', response.status);
    return response.data;
  }

  async clearLlmRole(role: LlmRole, signal?: AbortSignal): Promise<LlmRoles> {
    const response = await requestLlmRoleClear(role, signal === undefined ? undefined : { signal });
    if (response.status !== 200) throw unexpectedResponseError('clearLlmRole', response.status);
    return response.data;
  }

  async grantLlmProfileConsent(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    const response = await requestLlmProfileConsent(
      profileId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('grantLlmProfileConsent', response.status);
    return response.data;
  }

  async activateLlmProfile(
    profileId: string,
    consent: boolean,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    const response = await requestLlmProfileActivation(
      profileId,
      { consent },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('activateLlmProfile', response.status);
    return response.data;
  }

  async testLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileTestResult> {
    const response = await requestLlmProfileTest(
      profileId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('testLlmProfile', response.status);
    return response.data;
  }

  async discoverLlmProfileModels(profileId: string, signal?: AbortSignal): Promise<string[]> {
    const response = await requestLlmProfileModelDiscovery(
      profileId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('discoverLlmProfileModels', response.status);
    return response.data;
  }

  async discoverLlmProfileDraftModels(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<string[]> {
    const response = await requestLlmProfileDraftModelDiscovery(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('discoverLlmProfileDraftModels', response.status);
    return response.data;
  }

  async discoverLlmProfileDraftModelLimits(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmModelLimits> {
    const response = await requestLlmProfileDraftModelLimits(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('discoverLlmProfileDraftModelLimits', response.status);
    return response.data;
  }

  async previewDocumentSummary(
    request: PreviewDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummaryPreview> {
    const response = await requestDocumentSummaryPreview(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('previewDocumentSummary', response.status);
    return response.data;
  }

  async generateDocumentSummary(
    request: GenerateDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary> {
    const response = await requestDocumentSummaryGeneration(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('generateDocumentSummary', response.status);
    return response.data;
  }

  async getDocumentSummary(
    request: GetDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary | null> {
    const response = await requestDocumentSummaryGet(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('getDocumentSummary', response.status);
    return response.data;
  }

  async getCorpusThemeStatus(
    request: GetCorpusThemeStatusRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeStatus> {
    const response = await requestCorpusThemeStatus(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('getCorpusThemeStatus', response.status);
    return response.data;
  }

  async analyzeCorpusThemes(
    request: AnalyzeCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemesResponse> {
    const response = await requestCorpusThemesAnalysis(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('analyzeCorpusThemes', response.status);
    return response.data;
  }

  async exportCorpusThemes(
    request: ExportCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<ExportCorpusThemesResponse> {
    const response = await requestCorpusThemesExport(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('exportCorpusThemes', response.status);
    return response.data;
  }

  async getCorpusThemeSources(
    request: GetCorpusThemeSourcesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeSources> {
    const response = await requestCorpusThemeSources(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('getCorpusThemeSources', response.status);
    return response.data;
  }

  async previewRag(request: PreviewRagRequest, signal?: AbortSignal): Promise<RagPreview> {
    const response = await requestRagPreview(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('previewRag', response.status);
    return response.data;
  }

  async generateRagAnswer(
    request: GenerateRagAnswerRequest,
    signal?: AbortSignal,
  ): Promise<GenerateRagAnswerResponse> {
    const response = await requestRagGeneration(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('generateRagAnswer', response.status);
    return response.data;
  }

  async saveRagConversation(
    request: SaveRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation> {
    const response = await requestRagConversationSave(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('saveRagConversation', response.status);
    return response.data;
  }

  async listSavedRagConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation[]> {
    const response = await requestRagConversationList(
      { workspaceId },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('listSavedRagConversations', response.status);
    return response.data;
  }

  async deleteRagConversation(
    request: DeleteRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestRagConversationDeletion(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204)
      throw unexpectedResponseError('deleteRagConversation', response.status);
  }

  async resolveRagCitation(
    request: ResolveRagCitationRequest,
    signal?: AbortSignal,
  ): Promise<ResolvedRagCitation> {
    const response = await requestRagCitationResolution(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('resolveRagCitation', response.status);
    return response.data;
  }

  async getKnowledgeCapabilities(signal?: AbortSignal): Promise<KnowledgeCapabilities> {
    const response = await requestKnowledgeCapabilities(
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('getKnowledgeCapabilities', response.status);
    return response.data;
  }

  async listKnowledgeRoots(
    request: ListKnowledgeRootsRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeRoot[]> {
    const response = await requestKnowledgeRoots(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('listKnowledgeRoots', response.status);
    return response.data;
  }

  async parseKnowledgeQuery(
    request: ParseKnowledgeQueryRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeQueryInterpretation> {
    const response = await requestKnowledgeQueryParse(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('parseKnowledgeQuery', response.status);
    return response.data;
  }

  async planKnowledgeSearch(
    request: PlanKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchPlan> {
    const response = await requestKnowledgeSearchPlan(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('planKnowledgeSearch', response.status);
    return response.data;
  }

  /**
   * Aborting only drops this response, so the abort is also forwarded to
   * `POST /search/cancel` with the same `requestId`; otherwise the server
   * would keep retrieving for a search nobody is waiting for (task 0206).
   */
  async executeKnowledgeSearch(
    request: ExecuteKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchResult> {
    signal?.throwIfAborted();
    const cancel = (): void => {
      void this.cancelKnowledgeSearch({ requestId: request.requestId }).catch((error: unknown) => {
        console.warn('Failed to cancel knowledge search', error);
      });
    };
    signal?.addEventListener('abort', cancel, { once: true });
    try {
      const response = await requestKnowledgeSearchExecution(
        request,
        signal === undefined ? undefined : { signal },
      );
      // The response can win the race against a just-requested abort; a caller
      // that already gave up must still observe the cancellation, exactly as
      // the desktop host reports it.
      if (signal?.aborted === true)
        throw new DOMException('Knowledge search was cancelled', 'AbortError');
      if (response.status !== 200)
        throw unexpectedResponseError('executeKnowledgeSearch', response.status);
      return response.data;
    } finally {
      signal?.removeEventListener('abort', cancel);
    }
  }

  async cancelKnowledgeSearch(
    request: CancelKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestKnowledgeSearchCancellation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204)
      throw unexpectedResponseError('cancelKnowledgeSearch', response.status);
  }

  async resolveKnowledgeSource(
    request: ResolveKnowledgeSourceRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSourceLocation> {
    const response = await requestKnowledgeSourceResolution(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('resolveKnowledgeSource', response.status);
    return response.data;
  }

  /**
   * Answers from an already inspected evidence set. Aborting only drops this
   * response, so the abort is also forwarded to `POST /answer/cancel` with the
   * same `requestId`; otherwise the server would keep generating for an answer
   * nobody is waiting for (task 0207). Retrieval is never rerun here: a host
   * that no longer retains the evidence reports the typed conflict instead.
   */
  async generateKnowledgeAnswer(
    request: GenerateKnowledgeAnswerRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeAnswer> {
    signal?.throwIfAborted();
    const cancel = (): void => {
      void this.cancelKnowledgeAnswer({ requestId: request.requestId }).catch((error: unknown) => {
        console.warn('Failed to cancel knowledge answer', error);
      });
    };
    signal?.addEventListener('abort', cancel, { once: true });
    try {
      const response = await requestKnowledgeAnswerGeneration(
        request,
        signal === undefined ? undefined : { signal },
      );
      // The response can win the race against a just-requested abort; a caller
      // that already gave up must still observe the cancellation, exactly as
      // the desktop host reports it.
      if (signal?.aborted === true)
        throw new DOMException('Knowledge answer generation was cancelled', 'AbortError');
      if (response.status !== 200)
        throw unexpectedResponseError('generateKnowledgeAnswer', response.status);
      return response.data;
    } finally {
      signal?.removeEventListener('abort', cancel);
    }
  }

  async cancelKnowledgeAnswer(
    request: CancelKnowledgeAnswerRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestKnowledgeAnswerCancellation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204)
      throw unexpectedResponseError('cancelKnowledgeAnswer', response.status);
  }

  async listConnections(signal?: AbortSignal): Promise<Connection[]> {
    const response = await requestConnections(signal === undefined ? undefined : { signal });
    if (response.status !== 200) throw unexpectedResponseError('listConnections', response.status);
    return response.data;
  }

  async createConnection(
    request: CreateConnectionRequest,
    signal?: AbortSignal,
  ): Promise<Connection> {
    const response = await requestConnectionCreation(
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 201) throw unexpectedResponseError('createConnection', response.status);
    return response.data;
  }

  async getConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    const response = await requestConnection(
      connectionId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('getConnection', response.status);
    return response.data;
  }

  async updateConnection(
    connectionId: ConnectionId,
    request: UpdateConnectionRequest,
    signal?: AbortSignal,
  ): Promise<Connection> {
    const response = await requestConnectionUpdate(
      connectionId,
      request,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('updateConnection', response.status);
    return response.data;
  }

  async deleteConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<void> {
    const response = await requestConnectionDeletion(
      connectionId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('deleteConnection', response.status);
  }

  async connectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    const response = await requestConnectionConnect(
      connectionId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('connectConnection', response.status);
    return response.data;
  }

  async disconnectConnection(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<Connection> {
    const response = await requestConnectionDisconnect(
      connectionId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200)
      throw unexpectedResponseError('disconnectConnection', response.status);
    return response.data;
  }

  async testConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    const response = await requestConnectionTest(
      connectionId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('testConnection', response.status);
    return response.data;
  }

  async beginOneDriveAuthorization(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<BeginOneDriveAuthorizationResponse> {
    const authorizationWindow = globalThis.open('', '_blank');
    if (authorizationWindow === null) {
      throw new ApiError(0, {
        code: 'externalLinkBlocked',
        message: 'The browser blocked the Microsoft sign-in window.',
      });
    }
    authorizationWindow.opener = null;
    try {
      const response = await requestOneDriveAuthorizationBegin(
        connectionId,
        signal === undefined ? undefined : { signal },
      );
      if (response.status !== 201) {
        throw unexpectedResponseError('beginOneDriveAuthorization', response.status);
      }
      authorizationWindow.location.href = trustedOneDriveAuthorizationUrl(
        response.data.authorizationUrl,
      );
      return response.data;
    } catch (error) {
      authorizationWindow.close();
      throw error;
    }
  }

  async getOneDriveAuthorizationAttempt(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    const response = await requestOneDriveAuthorizationAttempt(
      attemptId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('getOneDriveAuthorizationAttempt', response.status);
    }
    return response.data;
  }

  async cancelOneDriveAuthorization(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    const response = await requestOneDriveAuthorizationCancel(
      attemptId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) {
      throw unexpectedResponseError('cancelOneDriveAuthorization', response.status);
    }
    return response.data;
  }

  async probeSshHostKey(connectionId: ConnectionId, signal?: AbortSignal): Promise<HostKeyProbe> {
    const response = await requestSshHostKeyProbe(
      connectionId,
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 200) throw unexpectedResponseError('probeSshHostKey', response.status);
    return response.data;
  }

  async acceptSshHostKey(
    connectionId: ConnectionId,
    fingerprint: string,
    signal?: AbortSignal,
  ): Promise<void> {
    const response = await requestSshHostKeyAcceptance(
      connectionId,
      { fingerprint },
      signal === undefined ? undefined : { signal },
    );
    if (response.status !== 204) throw unexpectedResponseError('acceptSshHostKey', response.status);
  }
}

function pluginIconThemeFromDto(dto: PluginIconThemeDto): PluginIconTheme {
  return {
    iconDefinitions: dto.iconDefinitions,
    ...(dto.file == null ? {} : { file: dto.file }),
    ...(dto.folder == null ? {} : { folder: dto.folder }),
    ...(dto.symlink == null ? {} : { symlink: dto.symlink }),
    fileExtensions: dto.fileExtensions,
    fileNames: dto.fileNames,
    folderNames: dto.folderNames,
    folderNamesExpanded: dto.folderNamesExpanded,
    mimePrefixes: dto.mimePrefixes,
  };
}

function actionFromDto(dto: ActionDescriptorDto): ActionDescriptor {
  return {
    id: dto.id,
    title: dto.title,
    ...(dto.description == null ? {} : { description: dto.description }),
    category: dto.category,
    defaultShortcuts: dto.defaultShortcuts ?? [],
    contextRequirements: { ...dto.contextRequirements },
    ...(dto.parameterSchema == null ? {} : { parameterSchema: dto.parameterSchema }),
    source:
      dto.source.kind === 'plugin'
        ? { kind: 'plugin', pluginId: dto.source.pluginId }
        : { kind: 'core' },
  };
}
