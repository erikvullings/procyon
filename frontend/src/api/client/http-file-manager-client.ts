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
  PluginIconTheme,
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
  SharedLink,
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
import {
  checksumPageFromDto,
  duplicatePageFromDto,
  verificationReportFromDto,
} from '../../models/checksum';
import { syncPlanItemToDto } from '../../models/comparison';
import { entryMetadataFromDto, entrySummaryFromDto } from '../../models/entry';
import type { NameIndex, NameIndexChoice } from '../../models/name-index';
import { networkHostsFromDto } from '../../models/network';
import { photoHitFromDto, sourceFilterBody } from '../../models/photos';
import type { Recipe, RecipePreview, RecipeRequest, RecipeRun } from '../../models/recipe';
import { comparisonPageFromDto, syncPlanFromDto } from '../../models/requests';
import { directorySnapshotFromDto } from '../../models/snapshot';
import type { ToolbarLayout } from '../../models/toolbar-layout';
import type { ReadVideoSubtitleRequest, VideoDescription, VideoSegment } from '../../models/video';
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
  getAgentFriction as requestAgentFriction,
  deleteAgentLesson as requestAgentLessonDeletion,
  rememberAgentLesson as requestAgentLessonRemembering,
  setAgentLessonStatus as requestAgentLessonStatus,
  listAgentLessons as requestAgentLessons,
  recordAnalystDecision as requestAnalystDecision,
  removeApplicationDockIcon as requestApplicationDockIconRemoval,
  discoverApplicationUninstallCandidates as requestApplicationUninstallDiscovery,
  applyAnalystExamples as requestApplyAnalystExamples,
  resolveArchiveEdit as requestArchiveEditResolution,
  listArchiveEdits as requestArchiveEdits,
  cacheArchivePassword as requestArchivePasswordCache,
  archiveSummary as requestArchiveSummary,
  assignFileTag as requestAssignFileTag,
  findBestSentence as requestBestSentence,
  calculate as requestCalculate,
  cancelLabellingJob as requestCancelLabellingJob,
  cancelRecipeRun as requestCancelRecipeRun,
  cancelStanceJob as requestCancelStanceJob,
  changeVaultPassword as requestChangeVaultPasswordCall,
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
  closeDiff as requestCloseDiff,
  closeSqliteView as requestCloseSqliteView,
  cancelComparison as requestComparisonCancel,
  getComparison as requestComparisonGet,
  startComparison as requestComparisonStart,
  analyzeConceptCounts as requestConceptCounts,
  listConceptRecords as requestConceptRecords,
  configureNameIndex as requestConfigureNameIndex,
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
  createFavicon as requestCreateFavicon,
  createFileTag as requestCreateFileTag,
  createFileWithContent as requestCreateFileWithContent,
  createVault as requestCreateVaultCall,
  openDailyNote as requestDailyNote,
  deleteFileTag as requestDeleteFileTag,
  deleteRecipe as requestDeleteRecipe,
  deleteRule as requestDeleteRule,
  deleteVaultItem as requestDeleteVaultItemCall,
  getDiagnostics as requestDiagnostics,
  diffFiles as requestDiffFiles,
  diffRows as requestDiffRows,
  listDirectory as requestDirectory,
  listDirectoryChildren as requestDirectoryChildren,
  setDirectoryWatches as requestDirectoryWatches,
  cancelDiskUsage as requestDiskUsageCancel,
  scanDiskUsage as requestDiskUsageScan,
  compareDiskUsageScan as requestDiskUsageScanCompare,
  deleteSavedDiskUsageScan as requestDiskUsageScanDelete,
  saveDiskUsageScan as requestDiskUsageScanSave,
  generateDocumentSummary as requestDocumentSummaryGeneration,
  getDocumentSummary as requestDocumentSummaryGet,
  previewDocumentSummary as requestDocumentSummaryPreview,
  closeDocxPreview as requestDocxPreviewClose,
  openDocxPreview as requestDocxPreviewOpen,
  readDocxPreviewResource as requestDocxPreviewResource,
  downloadEntry as requestDownloadEntry,
  dryRunRule as requestDryRunRule,
  cancelDuplicateScan as requestDuplicateScanCancel,
  getDuplicateScan as requestDuplicateScanGet,
  startDuplicateScan as requestDuplicateScanStart,
  ejectVolume as requestEject,
  getEntryMetadata as requestEntryMetadata,
  exportCase as requestExportCase,
  exportSettings as requestExportSettings,
  extractAudioCover as requestExtractAudioCover,
  nameFaceCluster as requestFaceClusterName,
  splitFaceCluster as requestFaceClusterSplit,
  listFaceClusters as requestFaceClustersList,
  mergeFaceClusters as requestFaceClustersMerge,
  getFaceCrop as requestFaceCrop,
  getFaceDetail as requestFaceDetailGet,
  getFacesComponent as requestFacesComponentGet,
  removeFacesComponent as requestFacesComponentRemove,
  enableFaces as requestFacesEnable,
  installFaces as requestFacesInstall,
  rejectFaces as requestFacesReject,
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
  freeLocalSpace as requestFreeLocalSpace,
  recordFrontendDiagnostic as requestFrontendDiagnostic,
  updateGemmaMedia as requestGemmaMediaUpdate,
  generateVaultPassword as requestGenerateVaultPasswordCall,
  geocodePlaces as requestGeocodePlaces,
  readGeoFile as requestGeoFile,
  getRecipeRun as requestGetRecipeRun,
  getVaultItem as requestGetVaultItemCall,
  getVaultStatus as requestGetVaultStatusCall,
  getVaultTotpCode as requestGetVaultTotpCodeCall,
  discardGitChanges as requestGitDiscard,
  getGitFileDiff as requestGitFileDiff,
  getFileGitHistory as requestGitFileHistory,
  getGitRepository as requestGitRepository,
  stageGitFiles as requestGitStage,
  getGitStagedChanges as requestGitStaged,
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
  getImageRendition as requestImageRendition,
  saveGeneratedImage as requestImageSave,
  readImageSummaries as requestImageSummaries,
  importIntoVault as requestImportIntoVaultCall,
  importRecipes as requestImportRecipes,
  importRules as requestImportRules,
  importSettings as requestImportSettings,
  inspectAttributes as requestInspectAttributes,
  inspectSplitSet as requestInspectSplitSet,
  discardInterruptedTransfer as requestInterruptedTransferDiscard,
  restartInterruptedTransfer as requestInterruptedTransferRestart,
  listInterruptedTransfers as requestInterruptedTransfers,
  keepDownloaded as requestKeepDownloaded,
  cancelKnowledgeAnswer as requestKnowledgeAnswerCancellation,
  generateKnowledgeAnswer as requestKnowledgeAnswerGeneration,
  getKnowledgeCapabilities as requestKnowledgeCapabilities,
  parseKnowledgeQuery as requestKnowledgeQueryParse,
  listKnowledgeRoots as requestKnowledgeRoots,
  cancelKnowledgeSearch as requestKnowledgeSearchCancellation,
  executeKnowledgeSearch as requestKnowledgeSearchExecution,
  planKnowledgeSearch as requestKnowledgeSearchPlan,
  resolveKnowledgeSource as requestKnowledgeSourceResolution,
  getLabellingJobs as requestLabellingJobs,
  cancelLinkDoctorScan as requestLinkDoctorScanCancel,
  getLinkDoctorScan as requestLinkDoctorScanGet,
  startLinkDoctorScan as requestLinkDoctorScanStart,
  getLinkOptions as requestLinkOptions,
  findLinkReplacements as requestLinkReplacementsFind,
  listCases as requestListCases,
  listFileTags as requestListFileTags,
  listRecipes as requestListRecipes,
  listRules as requestListRules,
  listSettingsBackups as requestListSettingsBackups,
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
  lockVault as requestLockVaultCall,
  discardMcpSecret as requestMcpSecretDiscard,
  storeMcpSecret as requestMcpSecretStore,
  mcpServerStatus as requestMcpServerStatus,
  resolveMetadataTokens as requestMetadataTokens,
  cancelMusicDuplicateScan as requestMusicDuplicateScanCancel,
  getMusicDuplicateScan as requestMusicDuplicateScanGet,
  startMusicDuplicateScan as requestMusicDuplicateScanStart,
  getNameIndex as requestNameIndex,
  navigatePane as requestNavigation,
  mountNetworkHost as requestNetworkHostMount,
  getNetworkHosts as requestNetworkHosts,
  saveNoteAttachment as requestNoteAttachment,
  getNoteBacklinks as requestNoteBacklinks,
  captureNote as requestNoteCapture,
  listNotes as requestNoteList,
  readNote as requestNoteRead,
  renameNote as requestNoteRename,
  previewNoteRename as requestNoteRenamePreview,
  getNotesPreferences as requestNotesPreferences,
  setNotesPreferences as requestNotesPreferencesSet,
  setNotesRoot as requestNotesRootSet,
  searchNotes as requestNotesSearch,
  getNotesSetup as requestNotesSetup,
  getOneDriveAuthorizationAttempt as requestOneDriveAuthorizationAttempt,
  beginOneDriveAuthorization as requestOneDriveAuthorizationBegin,
  cancelOneDriveAuthorization as requestOneDriveAuthorizationCancel,
  listOneDriveDrives as requestOneDriveDrives,
  openSqliteView as requestOpenSqliteView,
  openStructuredView as requestOpenStructuredView,
  cancelOperation as requestOperationCancel,
  getOperationCompanions as requestOperationCompanionsGet,
  pauseOperation as requestOperationPause,
  resumeOperation as requestOperationResume,
  startOperation as requestOperationStart,
  listOperations as requestOperations,
  undoOperation as requestOperationUndo,
  overruleStance as requestOverruleStance,
  setPaneActivity as requestPaneActivity,
  parseGeoText as requestParseGeoText,
  getPhotoBriefs as requestPhotoBriefs,
  resetReusedPhotoCaptions as requestPhotoCaptionsReset,
  getPhotoClusters as requestPhotoClusters,
  readPhotoCulling as requestPhotoCulling,
  excludePhotoFolder as requestPhotoFolderExclude,
  cancelPhotoJob as requestPhotoJobCancel,
  estimatePhotoJob as requestPhotoJobEstimate,
  getPhotoJobFailures as requestPhotoJobFailures,
  getPhotoJob as requestPhotoJobGet,
  startPhotoJob as requestPhotoJobStart,
  getPhotoOrphans as requestPhotoOrphansGet,
  getPhotoRecord as requestPhotoRecordGet,
  listPhotosBySource as requestPhotosBySource,
  markPhotosMine as requestPhotosMarkMine,
  searchPhotosOfPerson as requestPhotosOfPersonSearch,
  searchPhotos as requestPhotosSearch,
  selectPhotosBySource as requestPhotosSelectBySource,
  previewPhotoWriteBack as requestPhotoWriteBackPreview,
  startPhotoWriteBack as requestPhotoWriteBackStart,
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
  previewRecipe as requestPreviewRecipe,
  previewSettingsImport as requestPreviewSettingsImport,
  previewVaultImport as requestPreviewVaultImportCall,
  savePreviousVersionCopy as requestPreviousVersionCopy,
  openPreviousVersion as requestPreviousVersionOpen,
  restorePreviousVersion as requestPreviousVersionRestore,
  previousVersions as requestPreviousVersions,
  probeVaultFile as requestProbeVaultFileCall,
  querySqliteView as requestQuerySqliteView,
  resolveRagCitation as requestRagCitationResolution,
  deleteRagConversation as requestRagConversationDeletion,
  listSavedRagConversations as requestRagConversationList,
  saveRagConversation as requestRagConversationSave,
  generateRagAnswer as requestRagGeneration,
  previewRag as requestRagPreview,
  readAudioTags as requestReadAudioTags,
  readFileRange as requestReadFileRange,
  reloadVault as requestReloadVaultCall,
  useRememberedArchivePassword as requestRememberedArchivePassword,
  resolveLinkTarget as requestResolveLinkTarget,
  restoreSettingsBackup as requestRestoreSettingsBackup,
  revealVaultSecret as requestRevealVaultSecretCall,
  ruleActivity as requestRuleActivity,
  runRecipe as requestRunRecipe,
  getRuntimeCapabilities as requestRuntimeCapabilities,
  sampleConceptHits as requestSampleConceptHits,
  listSavedDiskUsageScans as requestSavedDiskUsageScans,
  saveEditableFile as requestSaveEditableFile,
  saveRecipe as requestSaveRecipe,
  saveRule as requestSaveRule,
  saveSessionCredentials as requestSaveSessionCredentials,
  saveVaultItem as requestSaveVaultItemCall,
  cancelSearch as requestSearchCancel,
  searchInFile as requestSearchInFile,
  startSearch as requestSearchStart,
  searchVaultItems as requestSearchVaultItemsCall,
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
  inspectSemanticJsonlFile as requestSemanticJsonlInspection,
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
  rescanSemanticRoot as requestSemanticRootRescan,
  updateSemanticRootWorkspaces as requestSemanticRootWorkspacesUpdate,
  uninstallSemanticComponents as requestSemanticUninstall,
  listSemanticVocabularies as requestSemanticVocabularies,
  attachSemanticVocabulary as requestSemanticVocabularyAttachment,
  deleteSemanticVocabulary as requestSemanticVocabularyDelete,
  exportSemanticVocabulary as requestSemanticVocabularyExport,
  importSemanticVocabulary as requestSemanticVocabularyImport,
  inspectSemanticVocabulary as requestSemanticVocabularyInspect,
  updateSemanticVocabularyLabelling as requestSemanticVocabularyLabellingUpdate,
  reviewSemanticConceptCandidate as requestSemanticVocabularyReview,
  getSettings as requestSettings,
  updateSettings as requestSettingsUpdate,
  setVaultKeychain as requestSetVaultKeychainCall,
  setVaultRecoveryCodeUsed as requestSetVaultRecoveryCodeUsedCall,
  setVaultSettings as requestSetVaultSettingsCall,
  createSharedLink as requestSharedLink,
  revokeSharedLink as requestSharedLinkRevocation,
  listSharedLinks as requestSharedLinks,
  createShareLink as requestShareLink,
  cancelSnapshotJob as requestSnapshotJobCancel,
  getSnapshotJob as requestSnapshotJobGet,
  startSnapshotJob as requestSnapshotJobStart,
  getSpotlightComment as requestSpotlightComment,
  setSpotlightComment as requestSpotlightCommentUpdate,
  importSshConfig as requestSshConfigImport,
  previewSshConfigImport as requestSshConfigPreview,
  acceptSshHostKey as requestSshHostKeyAcceptance,
  probeSshHostKey as requestSshHostKeyProbe,
  answerSshPrompt as requestSshPromptAnswer,
  getStanceJobStatus as requestStanceJobStatus,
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
  proposeThemeConcept as requestThemeConcept,
  getThemeGaps as requestThemeGaps,
  getThumbnail as requestThumbnail,
  clearThumbnailCache as requestThumbnailCacheClear,
  getToolbarLayout as requestToolbarLayout,
  resetToolbarLayout as requestToolbarLayoutReset,
  saveToolbarLayout as requestToolbarLayoutSave,
  getTrash as requestTrash,
  purgeTrashItems as requestTrashPurge,
  restoreTrashItems as requestTrashRestore,
  unlockVault as requestUnlockVaultCall,
  unlockVaultWithKeychain as requestUnlockVaultWithKeychainCall,
  updateCase as requestUpdateCase,
  updateFileTag as requestUpdateFileTag,
  validateRenameBatch as requestValidateRenameBatch,
  createEncryptedFolder as requestVaultFolderCreate,
  inspectEncryptedFolder as requestVaultFolderInspect,
  lockEncryptedFolder as requestVaultFolderLock,
  changeEncryptedFolderPassphrase as requestVaultFolderPassphrase,
  setEncryptedFolderSettings as requestVaultFolderSettings,
  getEncryptedFolders as requestVaultFolders,
  unlockEncryptedFolder as requestVaultFolderUnlock,
  verifyCaseManifest as requestVerifyCase,
  verifyConceptHits as requestVerifyConceptHits,
  describeVideo as requestVideoDescription,
  readVideoSubtitle as requestVideoSubtitle,
  analyzeVocabularyThemes as requestVocabularyThemesAnalysis,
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
import type { HydrationOutcomeDto } from '../generated/models/hydrationOutcomeDto';
import type {
  AutomationRuleDto,
  RecipeDto,
  RunRecipeRequestDto,
} from '../generated/models/index.ts';
import type { InvokeActionRequestDtoParameters } from '../generated/models/invokeActionRequestDtoParameters';
import type { PluginIconThemeDto } from '../generated/models/pluginIconThemeDto';
import { mediaTokenFor } from '../media-token';
import { getSessionToken } from '../session-token';
import {
  downloadUrl,
  downloadZipUrl,
  type UploadFileOptions,
  uploadFileInChunks,
} from './browser-transfer';
import { BrowserWindowHost } from './browser-window-host';
import { delegateMethods } from './compose-clients';
import type { DocumentPreviewClient } from './document-preview-client';
import type { FileManagerClient, NativeFileDrop } from './file-manager-client';
import { expectStatus, init } from './http-call';
import { HttpDocumentPreviewClient } from './http-document-preview-client';
import { createHttpTerminalClient } from './http-terminal-client';
import { buildMediaUrl, locationParameter } from './media-url';
import { trustedOneDriveAuthorizationUrl } from './onedrive-authorization-url';
import { operationFromDto } from './operation-mapping';
import type { PhotoJobOptions } from './photos-client';
import { semanticVocabularyFromDto } from './semantic-vocabulary-mapping';
import { searchScopeToDto, settingsFromDto, settingsToDto } from './settings-mapping';
import { toSharedLink } from './shared-link-mapping';
import { toolbarLayoutFromDto, toolbarLayoutToDto } from './toolbar-layout-mapping';
import { trashItemFromDto } from './trash-item';
import { buildVideoSegmentUrl, fetchVideoSegment } from './video-transport';
import { clearWebClipboard, copyWebClipboard } from './web-clipboard-secret';
import type { ImageRenditionOptions } from './workspace-client';

/** A browser cannot listen on the person's network, and a server must not do it for them. */
function lanUnavailable(): Promise<never> {
  return Promise.reject(new Error('transfer between computers needs the desktop app'));
}

/**
 * HTTP transport adapter, wrapping the Orval-generated client behind `FileManagerClient`
 * (spec §12). Every request goes through {@link expectStatus} (one status check and one
 * `unexpectedResponse` error shape) with {@link init} turning the optional `AbortSignal` into
 * request options. Features only the desktop host provides reject with
 * `desktopHostRequiredError`; the window host is the browser one and there is no terminal.
 * `RuntimeCapabilitiesDto`/`RuntimeCapabilities` are the same type (see
 * `models/runtime-capabilities.ts`), so no DTO mapping step is needed there; keep any real
 * DTO → model mapping in one shared module so the Tauri/mock adapters can reuse it.
 */
export interface HttpFileManagerClient extends DocumentPreviewClient {}

// biome-ignore lint/suspicious/noUnsafeDeclarationMerging: `delegateMethods` installs these methods.
export class HttpFileManagerClient implements FileManagerClient {
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly documentPreviewClient = new HttpDocumentPreviewClient();
  readonly supportsAppUpdates = false;
  readonly supportsAppDataRemoval = false;
  readonly windowHost = new BrowserWindowHost();
  readonly terminal = createHttpTerminalClient();
  async openExternalUrl(url: string): Promise<void> {
    const opened = globalThis.open(url, '_blank', 'noopener,noreferrer');
    if (opened === null)
      throw new ApiError(0, {
        code: 'externalLinkBlocked',
        message: 'The browser blocked the external link.',
      });
    opened.opener = null;
  }
  private readonly eventStream = new SseEventStream({
    // The device token never travels in a URL.
    tokenProvider: () =>
      getSessionToken() === undefined ? undefined : mediaTokenFor('/api/v1/events'),
  });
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

  readonly watchesClipboard = false;

  readClipboardHistory(): Promise<null> {
    return Promise.resolve(null);
  }

  clearClipboardHistory(): Promise<void> {
    return Promise.resolve();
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

  subscribeLaunches(_listener: () => void): Promise<Unsubscribe> {
    return Promise.resolve(() => undefined);
  }

  takeLaunchReveals(_workspaceId: WorkspaceId): Promise<readonly LaunchReveal[]> {
    return Promise.resolve([]);
  }

  getShellIntegrations(): Promise<readonly ShellIntegrationStatus[]> {
    return Promise.resolve([]);
  }

  setShellIntegration(
    _integration: ShellIntegration,
    _enabled: boolean,
  ): Promise<readonly ShellIntegrationStatus[]> {
    return Promise.resolve([]);
  }

  subscribeNativeFileDrops(_listener: (drop: NativeFileDrop) => void): Promise<Unsubscribe> {
    return Promise.resolve(() => undefined);
  }

  async cacheArchivePassword(
    request: ArchiveCredentialRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'cacheArchivePassword',
      204,
      requestArchivePasswordCache(
        { ...request, remember: request.remember ?? false },
        init(signal),
      ),
    );
  }

  async useRememberedArchivePassword(
    request: RememberedArchivePasswordRequest,
    signal?: AbortSignal,
  ): Promise<boolean> {
    const data = await expectStatus(
      'useRememberedArchivePassword',
      200,
      requestRememberedArchivePassword(request, init(signal)),
    );
    return (data as { applied: boolean }).applied;
  }

  async listArchiveEdits(signal?: AbortSignal): Promise<ArchiveEdit[]> {
    const data = await expectStatus('listArchiveEdits', 200, requestArchiveEdits(init(signal)));
    return data as ArchiveEdit[];
  }

  async resolveArchiveEdit(
    request: ResolveArchiveEditRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'resolveArchiveEdit',
      204,
      requestArchiveEditResolution(request, init(signal)),
    );
  }
  async getRuntimeCapabilities(signal?: AbortSignal): Promise<RuntimeCapabilities> {
    const response = await requestRuntimeCapabilities(init(signal));
    return response.data;
  }

  async getSemanticComponentCapabilities(
    signal?: AbortSignal,
  ): Promise<SemanticComponentCapabilities> {
    const response = await requestSemanticComponentCapabilities(init(signal));
    return response.data;
  }

  async getSemanticComponentStatus(signal?: AbortSignal): Promise<SemanticComponentStatus> {
    return expectStatus(
      'getSemanticComponentStatus',
      200,
      requestSemanticComponentStatus(init(signal)),
    );
  }

  async listSemanticComponentProfiles(signal?: AbortSignal): Promise<SemanticModelProfile[]> {
    return expectStatus(
      'listSemanticComponentProfiles',
      200,
      requestSemanticProfiles(init(signal)),
    );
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
    return expectStatus(
      'createSemanticComponentInstallationOffer',
      200,
      requestSemanticInstallationOfferCreation(request, init(signal)),
    );
  }

  async acceptSemanticComponentInstallationOffer(
    request: AcceptSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallReceipt> {
    return expectStatus(
      'acceptSemanticComponentInstallationOffer',
      200,
      requestSemanticInstallationOfferAcceptance(request, init(signal)),
    );
  }

  async pauseSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'pauseSemanticComponentIndexing',
      204,
      requestSemanticComponentIndexingPause(init(signal)),
    );
  }

  async resumeSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'resumeSemanticComponentIndexing',
      204,
      requestSemanticComponentIndexingResume(init(signal)),
    );
  }

  async createSemanticComponentIndexRemovalPlan(
    request: CreateSemanticIndexRemovalPlanRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalPlan> {
    return expectStatus(
      'createSemanticComponentIndexRemovalPlan',
      200,
      requestSemanticComponentIndexRemovalPlanCreation(request, init(signal)),
    );
  }

  async confirmSemanticComponentIndexRemoval(
    request: ConfirmSemanticIndexRemovalRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalReceipt> {
    return expectStatus(
      'confirmSemanticComponentIndexRemoval',
      200,
      requestSemanticComponentIndexRemovalConfirmation(request, init(signal)),
    );
  }

  async moveSemanticComponentData(
    request: MoveSemanticDataRequest,
    signal?: AbortSignal,
  ): Promise<SemanticDataMoveReceipt> {
    return expectStatus(
      'moveSemanticComponentData',
      200,
      requestSemanticComponentDataMove(request, init(signal)),
    );
  }

  async uninstallSemanticComponents(
    request: UninstallSemanticComponentsRequest,
    signal?: AbortSignal,
  ): Promise<SemanticUninstallReceipt> {
    return expectStatus(
      'uninstallSemanticComponents',
      200,
      requestSemanticUninstall(request, init(signal)),
    );
  }

  async installSemanticComponentWorkerPatch(
    request: InstallSemanticWorkerPatchRequest,
    signal?: AbortSignal,
  ): Promise<SemanticWorkerPatchResponse> {
    return expectStatus(
      'installSemanticComponentWorkerPatch',
      200,
      requestSemanticComponentWorkerPatch(request, init(signal)),
    );
  }

  async importSemanticComponentLocalModel(
    request: ImportSemanticLocalModelRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return expectStatus(
      'importSemanticComponentLocalModel',
      200,
      requestSemanticLocalModelImport(request, init(signal)),
    );
  }

  async planSemanticComponentModelMigration(
    request: PlanSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return expectStatus(
      'planSemanticComponentModelMigration',
      200,
      requestSemanticModelMigrationPlan(request, init(signal)),
    );
  }

  async confirmSemanticComponentModelMigration(
    request: ConfirmSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return expectStatus(
      'confirmSemanticComponentModelMigration',
      200,
      requestSemanticModelMigrationConfirmation(request, init(signal)),
    );
  }

  async checkpointSemanticComponentModelMigration(
    request: CheckpointSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return expectStatus(
      'checkpointSemanticComponentModelMigration',
      200,
      requestSemanticModelMigrationCheckpoint(request, init(signal)),
    );
  }

  async completeSemanticComponentModelMigration(
    request: CompleteSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelSelection> {
    return expectStatus(
      'completeSemanticComponentModelMigration',
      200,
      requestSemanticModelMigrationCompletion(request, init(signal)),
    );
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
    const response = await requestSemanticLibraryCapabilities(init(signal));
    return response.data;
  }

  async getSemanticLibraryStatus(signal?: AbortSignal): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'getSemanticLibraryStatus',
      200,
      requestSemanticLibraryStatus(init(signal)),
    );
  }

  async rescanSemanticRoot(rootId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('rescanSemanticRoot', 204, requestSemanticRootRescan(rootId, init(signal)));
  }

  async updateGemmaMedia(
    request: UpdateGemmaMediaRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus('updateGemmaMedia', 200, requestGemmaMediaUpdate(request, init(signal)));
  }

  async listSemanticVocabularies(signal?: AbortSignal): Promise<readonly SemanticVocabulary[]> {
    const vocabularies = await expectStatus(
      'semanticVocabulary',
      200,
      requestSemanticVocabularies(init(signal)),
    );
    return vocabularies.map(semanticVocabularyFromDto);
  }

  async inspectSemanticVocabulary(document: string, signal?: AbortSignal): Promise<SkosDocument> {
    return expectStatus(
      'inspectSemanticVocabulary',
      200,
      requestSemanticVocabularyInspect({ document }, init(signal)),
    );
  }

  async importSemanticVocabulary(
    document: string,
    scheme?: string,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await expectStatus(
      'semanticVocabulary',
      201,
      requestSemanticVocabularyImport(
        { document, ...(scheme === undefined ? {} : { scheme }) },
        init(signal),
      ),
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async updateSemanticVocabularyLabelling(
    request: UpdateSemanticVocabularyLabellingRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await expectStatus(
      'semanticVocabulary',
      200,
      requestSemanticVocabularyLabellingUpdate(request, init(signal)),
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async exportSemanticVocabulary(vocabularyId: string, signal?: AbortSignal): Promise<string> {
    const data = await expectStatus(
      'semanticVocabulary',
      200,
      requestSemanticVocabularyExport({ vocabularyId }, init(signal)),
    );
    return data.skosJson;
  }

  async attachSemanticVocabulary(
    request: AttachSemanticVocabularyRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await expectStatus(
      'semanticVocabulary',
      200,
      requestSemanticVocabularyAttachment(request, init(signal)),
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async reviewSemanticConceptCandidate(
    request: ReviewConceptCandidateRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    const vocabulary = await expectStatus(
      'semanticVocabulary',
      200,
      requestSemanticVocabularyReview(request, init(signal)),
    );
    return semanticVocabularyFromDto(vocabulary);
  }

  async deleteSemanticVocabulary(
    vocabularyId: string,
    confirmAffected: boolean,
    signal?: AbortSignal,
  ): Promise<DeleteSemanticVocabularyImpact> {
    return expectStatus(
      'semanticVocabulary',
      200,
      requestSemanticVocabularyDelete({ vocabularyId, confirmAffected }, init(signal)),
    );
  }

  async getSemanticFolderStatus(
    request: GetSemanticFolderStatusRequest,
    signal?: AbortSignal,
  ): Promise<SemanticFolderStatus> {
    return expectStatus(
      'getSemanticFolderStatus',
      200,
      requestSemanticFolderStatus(request, init(signal)),
    );
  }

  async inspectSemanticJsonlFile(
    request: InspectSemanticJsonlRequest,
    signal?: AbortSignal,
  ): Promise<SemanticJsonlInspection> {
    return expectStatus(
      'inspectSemanticJsonlFile',
      200,
      requestSemanticJsonlInspection(request, init(signal)),
    );
  }

  async previewSemanticEnrolment(
    request: PreviewSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticEnrolmentPreview> {
    return expectStatus(
      'previewSemanticEnrolment',
      200,
      requestSemanticEnrolmentPreview(request, init(signal)),
    );
  }

  async confirmSemanticEnrolment(
    request: ConfirmSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'confirmSemanticEnrolment',
      200,
      requestSemanticEnrolmentConfirmation(request, init(signal)),
    );
  }

  async planSemanticExclusion(
    request: PlanSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticExclusionPlan> {
    return expectStatus(
      'planSemanticExclusion',
      200,
      requestSemanticExclusionPlan(request, init(signal)),
    );
  }

  async confirmSemanticExclusion(
    request: ConfirmSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'confirmSemanticExclusion',
      200,
      requestSemanticExclusionConfirmation(request, init(signal)),
    );
  }

  async resumeSemanticCleanup(
    request: ResumeSemanticCleanupRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'resumeSemanticCleanup',
      200,
      requestSemanticCleanupResume(request, init(signal)),
    );
  }

  async pauseSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'pauseSemanticLibrary',
      200,
      requestSemanticLibraryPause(request, init(signal)),
    );
  }

  async resumeSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'resumeSemanticLibrary',
      200,
      requestSemanticLibraryResume(request, init(signal)),
    );
  }

  async updateSemanticEligibilityOverrides(
    request: UpdateSemanticEligibilityOverridesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'updateSemanticEligibilityOverrides',
      200,
      requestSemanticEligibilityOverridesUpdate(request, init(signal)),
    );
  }

  async updateSemanticRootWorkspaces(
    request: UpdateSemanticRootWorkspacesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return expectStatus(
      'updateSemanticRootWorkspaces',
      200,
      requestSemanticRootWorkspacesUpdate(request, init(signal)),
    );
  }

  async scanDiskUsage(request: ScanDiskUsageRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('scanDiskUsage', 202, requestDiskUsageScan(request, init(signal)));
  }

  async cancelDiskUsage(scanId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('cancelDiskUsage', 204, requestDiskUsageCancel(scanId, init(signal)));
  }

  async saveDiskUsageScan(
    request: SaveDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<SavedDiskUsageScan> {
    return expectStatus('saveDiskUsageScan', 200, requestDiskUsageScanSave(request, init(signal)));
  }

  async listSavedDiskUsageScans(
    request: ListSavedDiskUsageScansRequest,
    signal?: AbortSignal,
  ): Promise<ListSavedDiskUsageScansResult> {
    return expectStatus(
      'listSavedDiskUsageScans',
      200,
      requestSavedDiskUsageScans(request, init(signal)),
    );
  }

  async deleteSavedDiskUsageScan(
    request: DeleteSavedDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'deleteSavedDiskUsageScan',
      204,
      requestDiskUsageScanDelete(request, init(signal)),
    );
  }

  async compareDiskUsageScan(
    request: CompareDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<DiskUsageComparison> {
    return expectStatus(
      'compareDiskUsageScan',
      200,
      requestDiskUsageScanCompare(request, init(signal)),
    );
  }

  async getDiagnostics(signal?: AbortSignal): Promise<DiagnosticsResult> {
    const response = await requestDiagnostics(init(signal));
    return response.data;
  }

  async recordFrontendDiagnostic(error: FrontendDiagnostic, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'recordFrontendDiagnostic',
      204,
      requestFrontendDiagnostic(error, init(signal)),
    );
  }

  async getSystemLocations(signal?: AbortSignal): Promise<SystemLocation[]> {
    const data = await expectStatus(
      'getSystemLocations',
      200,
      requestSystemLocations(init(signal)),
    );
    return data.map((item) => ({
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

  async getNetworkHosts(signal?: AbortSignal): Promise<NetworkHosts> {
    return networkHostsFromDto(
      await expectStatus('getNetworkHosts', 200, requestNetworkHosts(init(signal))),
    );
  }

  async mountNetworkHost(host: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('mountNetworkHost', 204, requestNetworkHostMount({ host }, init(signal)));
  }

  async getVolumes(signal?: AbortSignal): Promise<Volume[]> {
    const data = await expectStatus('getVolumes', 200, requestVolumes(init(signal)));
    return data.map((item) => ({
      name: item.name,
      location: { ...item.location },
      ejectable: item.ejectable,
    }));
  }

  async saveSessionCredentials(signal?: AbortSignal): Promise<RuntimeCapabilities> {
    return await expectStatus(
      'saveSessionCredentials',
      200,
      requestSaveSessionCredentials(init(signal)),
    );
  }

  async getNameIndex(signal?: AbortSignal): Promise<NameIndex> {
    return await expectStatus('getNameIndex', 200, requestNameIndex(init(signal)));
  }

  async configureNameIndex(choice: NameIndexChoice, signal?: AbortSignal): Promise<NameIndex> {
    return await expectStatus(
      'configureNameIndex',
      200,
      requestConfigureNameIndex(
        {
          folders: choice.folders.map((folder) => ({ ...folder })),
          excluded: [...choice.excluded],
        },
        init(signal),
      ),
    );
  }

  async ejectVolume(location: Location, signal?: AbortSignal): Promise<void> {
    await expectStatus('ejectVolume', 204, requestEject({ location }, init(signal)));
  }

  async getTrash(signal?: AbortSignal): Promise<TrashItem[]> {
    const data = await expectStatus('getTrash', 200, requestTrash(init(signal)));
    return data.map(trashItemFromDto);
  }

  async restoreTrashItems(ids: readonly string[], signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'restoreTrashItems',
      204,
      requestTrashRestore({ ids: [...ids] }, init(signal)),
    );
  }

  async purgeTrashItems(
    ids: readonly string[],
    signal?: AbortSignal,
  ): Promise<{ removed: number }> {
    return expectStatus('purgeTrashItems', 200, requestTrashPurge({ ids: [...ids] }, init(signal)));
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
      const response = await requestFileIcon({ uri: sampleLocationUri }, init(signal));
      if (response.status !== 200) return undefined;
      return new Uint8Array(await response.data.arrayBuffer());
    } catch {
      return undefined;
    }
  }

  async downloadEntry(location: Location, signal?: AbortSignal): Promise<HydrationOutcomeDto> {
    return expectStatus(
      'downloadEntry',
      200,
      requestDownloadEntry(
        { location: { providerId: location.providerId, uri: location.uri } },
        init(signal),
      ),
    );
  }

  async freeLocalSpace(location: Location, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'freeLocalSpace',
      204,
      requestFreeLocalSpace(
        { location: { providerId: location.providerId, uri: location.uri } },
        init(signal),
      ),
    );
  }

  async keepDownloaded(location: Location, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'keepDownloaded',
      204,
      requestKeepDownloaded(
        { location: { providerId: location.providerId, uri: location.uri } },
        init(signal),
      ),
    );
  }

  async clearThumbnailCache(signal?: AbortSignal): Promise<void> {
    await requestThumbnailCacheClear(init(signal));
  }

  async getThumbnail(
    locationUri: string,
    size: 'small' | 'medium' | 'large',
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      const response = await requestThumbnail({ uri: locationUri, size }, init(signal));
      if (response.status !== 200) return undefined;
      return new Uint8Array(await response.data.arrayBuffer());
    } catch {
      return undefined;
    }
  }

  async getImageRendition(
    location: FileLocation,
    options: ImageRenditionOptions,
    signal?: AbortSignal,
  ): Promise<Uint8Array> {
    const data = await expectStatus(
      'getImageRendition',
      200,
      requestImageRendition({ uri: location.uri, ...options }, init(signal)),
    );
    return new Uint8Array(await data.arrayBuffer());
  }

  async getFinderTags(locationUri: string, signal?: AbortSignal): Promise<FinderTags | undefined> {
    try {
      const response = await requestFinderTags({ uri: locationUri }, init(signal));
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
    return expectStatus(
      'setFinderTags',
      200,
      requestFinderTagsUpdate(tags, { uri: locationUri }, init(signal)),
    );
  }

  async getSpotlightComment(
    locationUri: string,
    signal?: AbortSignal,
  ): Promise<SpotlightComment | undefined> {
    try {
      const response = await requestSpotlightComment({ uri: locationUri }, init(signal));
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
    return expectStatus(
      'setSpotlightComment',
      200,
      requestSpotlightCommentUpdate(comment, { uri: locationUri }, init(signal)),
    );
  }

  async getSettings(signal?: AbortSignal): Promise<Settings> {
    return settingsFromDto((await requestSettings(init(signal))).data);
  }

  async manageWatchedFolders(request: OrganizerRequest): Promise<OrganizerResponse> {
    const response = await requestWatchedFolders(request);
    if (response.status !== 200)
      throw unexpectedResponseError('manageWatchedFolders', response.status);
    return response.data;
  }

  async estimatePhotoJob(
    root: Location,
    options?: PhotoJobOptions,
    signal?: AbortSignal,
  ): Promise<PhotoEstimate> {
    return expectStatus(
      'estimatePhotoJob',
      200,
      requestPhotoJobEstimate({ root, captions: options?.captions ?? false }, init(signal)),
    );
  }

  async startPhotoJob(
    root: Location,
    options?: PhotoJobOptions,
    signal?: AbortSignal,
  ): Promise<string> {
    const data = await expectStatus(
      'startPhotoJob',
      201,
      requestPhotoJobStart({ root, captions: options?.captions ?? false }, init(signal)),
    );
    return data.jobId;
  }

  async getPhotoJob(jobId: string, signal?: AbortSignal): Promise<PhotoJobProgress> {
    return expectStatus('getPhotoJob', 200, requestPhotoJobGet(jobId, init(signal)));
  }

  async getPhotoJobFailures(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoFailuresPage> {
    return expectStatus(
      'getPhotoJobFailures',
      200,
      requestPhotoJobFailures(
        jobId,
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
        },
        init(signal),
      ),
    );
  }

  async cancelPhotoJob(jobId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('cancelPhotoJob', 204, requestPhotoJobCancel(jobId, init(signal)));
  }

  async getPhotoRecord(location: Location, signal?: AbortSignal): Promise<PhotoRecord | undefined> {
    const data = await expectStatus(
      'getPhotoRecord',
      200,
      requestPhotoRecordGet({ location }, init(signal)),
    );
    return data.record ?? undefined;
  }

  async getPhotoBriefs(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<readonly PhotoBrief[]> {
    const data = await expectStatus(
      'getPhotoBriefs',
      200,
      requestPhotoBriefs({ locations: [...locations] }, init(signal)),
    );
    return data.briefs;
  }

  async getPhotoClusters(
    locations: readonly Location[],
    options: PhotoClusterOptions,
    signal?: AbortSignal,
  ): Promise<PhotoClusters> {
    return expectStatus(
      'getPhotoClusters',
      200,
      requestPhotoClusters({ locations: [...locations], ...options }, init(signal)),
    );
  }

  async resetReusedPhotoCaptions(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<number> {
    const data = await expectStatus(
      'resetReusedPhotoCaptions',
      200,
      requestPhotoCaptionsReset({ locations: [...locations] }, init(signal)),
    );
    return data.reset;
  }

  async listPhotosBySource(
    filter: PhotoSourceFilter,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoSourcePage> {
    return expectStatus(
      'listPhotosBySource',
      200,
      requestPhotosBySource(
        {
          filter: sourceFilterBody(filter),
          offset: options?.offset ?? 0,
          ...(options?.limit ? { limit: options.limit } : {}),
        },
        init(signal),
      ),
    );
  }

  async selectPhotosBySource(
    filter: PhotoSourceFilter,
    signal?: AbortSignal,
  ): Promise<PhotoSourceSelection> {
    return expectStatus(
      'selectPhotosBySource',
      200,
      requestPhotosSelectBySource({ filter: sourceFilterBody(filter) }, init(signal)),
    );
  }

  async markPhotosMine(
    locations: readonly Location[],
    mine: boolean,
    signal?: AbortSignal,
  ): Promise<number> {
    const data = await expectStatus(
      'markPhotosMine',
      200,
      requestPhotosMarkMine({ locations: [...locations], mine }, init(signal)),
    );
    return data.changed;
  }

  async getPhotoOrphans(
    root: Location,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoOrphansPage> {
    return expectStatus(
      'getPhotoOrphans',
      200,
      requestPhotoOrphansGet(
        { root, offset: options?.offset ?? 0, ...(options?.limit ? { limit: options.limit } : {}) },
        init(signal),
      ),
    );
  }

  async previewPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<PhotoWriteBackPreview> {
    return expectStatus(
      'previewPhotoWriteBack',
      200,
      requestPhotoWriteBackPreview({ photos: [...photos], options }, init(signal)),
    );
  }

  async startPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<StartPhotoWriteBackResult> {
    const data = await expectStatus(
      'startPhotoWriteBack',
      201,
      requestPhotoWriteBackStart({ photos: [...photos], options }, init(signal)),
    );
    return {
      ...(data.operation == null ? {} : { operation: operationFromDto(data.operation) }),
      leftOut: data.leftOut,
    };
  }

  async getOperationCompanions(
    type: OperationKind,
    sources: readonly Location[],
    signal?: AbortSignal,
  ): Promise<OperationCompanions> {
    return expectStatus(
      'getOperationCompanions',
      200,
      requestOperationCompanionsGet({ operationType: type, sources: [...sources] }, init(signal)),
    );
  }

  async excludePhotoFolder(
    location: Location,
    signal?: AbortSignal,
  ): Promise<PhotoExclusionResult> {
    return expectStatus(
      'excludePhotoFolder',
      200,
      requestPhotoFolderExclude({ location }, init(signal)),
    );
  }

  async searchPhotos(query: string, limit?: number, signal?: AbortSignal): Promise<PhotoHit[]> {
    const data = await expectStatus(
      'searchPhotos',
      200,
      requestPhotosSearch({ query, ...(limit === undefined ? {} : { limit }) }, init(signal)),
    );
    return data.hits.map(photoHitFromDto);
  }

  getFacesComponent(signal?: AbortSignal): Promise<FacesComponentStatus> {
    return expectStatus('getFacesComponent', 200, requestFacesComponentGet(init(signal)));
  }

  enableFaces(request: EnableFacesRequest, signal?: AbortSignal): Promise<FacesComponentStatus> {
    return expectStatus('enableFaces', 200, requestFacesEnable(request, init(signal)));
  }

  installFaces(signal?: AbortSignal): Promise<FacesComponentStatus> {
    return expectStatus('installFaces', 200, requestFacesInstall(init(signal)));
  }

  removeFacesComponent(signal?: AbortSignal): Promise<RemoveFacesResult> {
    return expectStatus('removeFacesComponent', 200, requestFacesComponentRemove(init(signal)));
  }

  listFaceClusters(
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<FaceClusterPage> {
    return expectStatus(
      'listFaceClusters',
      200,
      requestFaceClustersList(
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
        },
        init(signal),
      ),
    );
  }

  async nameFaceCluster(
    clusterId: number,
    name: string | undefined,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'nameFaceCluster',
      204,
      requestFaceClusterName({ clusterId, ...(name === undefined ? {} : { name }) }, init(signal)),
    );
  }

  async mergeFaceClusters(
    targetId: number,
    sourceIds: readonly number[],
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'mergeFaceClusters',
      204,
      requestFaceClustersMerge({ targetId, sourceIds: [...sourceIds] }, init(signal)),
    );
  }

  async splitFaceCluster(
    clusterId: number,
    faceIds: readonly string[],
    signal?: AbortSignal,
  ): Promise<number> {
    const data = await expectStatus(
      'splitFaceCluster',
      200,
      requestFaceClusterSplit({ clusterId, faceIds: [...faceIds] }, init(signal)),
    );
    return data.clusterId;
  }

  rejectFaces(
    target: { faceIds?: readonly string[]; clusterId?: number },
    signal?: AbortSignal,
  ): Promise<RejectFacesResult> {
    return expectStatus(
      'rejectFaces',
      200,
      requestFacesReject(
        {
          faceIds: [...(target.faceIds ?? [])],
          ...(target.clusterId === undefined ? {} : { clusterId: target.clusterId }),
        },
        init(signal),
      ),
    );
  }

  getFaceDetail(faceId: string, signal?: AbortSignal): Promise<FaceDetail> {
    return expectStatus('getFaceDetail', 200, requestFaceDetailGet(faceId, init(signal)));
  }

  async getFaceCrop(
    faceId: string,
    edge?: number,
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    try {
      const response = await requestFaceCrop(
        faceId,
        edge === undefined ? undefined : { edge },
        init(signal),
      );
      if (response.status !== 200) return undefined;
      return new Uint8Array(await response.data.arrayBuffer());
    } catch {
      return undefined;
    }
  }

  async searchPhotosOfPerson(
    query: string,
    limit?: number,
    signal?: AbortSignal,
  ): Promise<PhotoHit[]> {
    const data = await expectStatus(
      'searchPhotosOfPerson',
      200,
      requestPhotosOfPersonSearch(
        { query, ...(limit === undefined ? {} : { limit }) },
        init(signal),
      ),
    );
    return data.hits.map(photoHitFromDto);
  }

  getEncryptedFolders(): Promise<EncryptedFolders> {
    return expectStatus('getEncryptedFolders', 200, requestVaultFolders(init(undefined)));
  }

  unlockEncryptedFolder(
    folder: Location,
    passphrase: string | undefined,
    remember: boolean,
  ): Promise<EncryptedFolder> {
    return expectStatus(
      'unlockEncryptedFolder',
      200,
      requestVaultFolderUnlock(
        { folder, passphrase: passphrase ?? null, remember },
        init(undefined),
      ),
    );
  }

  inspectEncryptedFolder(folder: Location): Promise<EncryptedFolderInspection> {
    return expectStatus(
      'inspectEncryptedFolder',
      200,
      requestVaultFolderInspect({ folder }, init(undefined)),
    );
  }

  createEncryptedFolder(folder: Location, passphrase: string, remember: boolean, name?: string) {
    return expectStatus(
      'createEncryptedFolder',
      201,
      requestVaultFolderCreate(
        { folder, passphrase, remember, name: name ?? null },
        init(undefined),
      ),
    );
  }

  async changeEncryptedFolderPassphrase(
    folder: Location,
    proof: EncryptedFolderProof,
    next: string,
  ): Promise<void> {
    await expectStatus(
      'changeEncryptedFolderPassphrase',
      204,
      requestVaultFolderPassphrase({ folder, ...proof, next }, init(undefined)),
    );
  }

  lockEncryptedFolder(location: Location): Promise<EncryptedFolders> {
    return expectStatus(
      'lockEncryptedFolder',
      200,
      requestVaultFolderLock({ location }, init(undefined)),
    );
  }

  setEncryptedFolderIdleMinutes(idleMinutes: number): Promise<EncryptedFolders> {
    return expectStatus(
      'setEncryptedFolderSettings',
      200,
      requestVaultFolderSettings({ idleMinutes }, init(undefined)),
    );
  }

  getVaultStatus(signal?: AbortSignal): Promise<VaultStatus> {
    return expectStatus('getVaultStatus', 200, requestGetVaultStatusCall(init(signal)));
  }

  async listRules(): Promise<AutomationRule[]> {
    const data = await expectStatus('listRules', 200, requestListRules(init(undefined)));
    return data as AutomationRule[];
  }

  async saveRule(rule: AutomationRule): Promise<AutomationRule> {
    const data = await expectStatus(
      'saveRule',
      200,
      requestSaveRule(rule as AutomationRuleDto, init(undefined)),
    );
    return data as AutomationRule;
  }

  async deleteRule(ruleId: string): Promise<void> {
    await expectStatus('deleteRule', 204, requestDeleteRule(ruleId, init(undefined)));
  }

  async importRules(document: string): Promise<AutomationRule[]> {
    const data = await expectStatus(
      'importRules',
      200,
      requestImportRules({ document }, init(undefined)),
    );
    return data as AutomationRule[];
  }

  async dryRunRule(rule: AutomationRule): Promise<RuleDryRun> {
    const data = await expectStatus(
      'dryRunRule',
      200,
      requestDryRunRule(rule as AutomationRuleDto, init(undefined)),
    );
    return data as RuleDryRun;
  }

  async ruleActivity(): Promise<RuleActivity[]> {
    const data = await expectStatus('ruleActivity', 200, requestRuleActivity(init(undefined)));
    return data as RuleActivity[];
  }

  async listRecipes(): Promise<Recipe[]> {
    const data = await expectStatus('listRecipes', 200, requestListRecipes(init(undefined)));
    return data as Recipe[];
  }

  async saveRecipe(recipe: Recipe): Promise<Recipe> {
    const data = await expectStatus(
      'saveRecipe',
      200,
      requestSaveRecipe(recipe as RecipeDto, init(undefined)),
    );
    return data as Recipe;
  }

  async deleteRecipe(recipeId: string): Promise<void> {
    await expectStatus('deleteRecipe', 204, requestDeleteRecipe(recipeId, init(undefined)));
  }

  async importRecipes(document: string): Promise<Recipe[]> {
    const data = await expectStatus(
      'importRecipes',
      200,
      requestImportRecipes({ document }, init(undefined)),
    );
    return data as Recipe[];
  }

  async previewRecipe(request: RecipeRequest): Promise<RecipePreview> {
    const data = await expectStatus(
      'previewRecipe',
      200,
      requestPreviewRecipe(request as RunRecipeRequestDto, init(undefined)),
    );
    return data as RecipePreview;
  }

  async runRecipe(request: RecipeRequest): Promise<RecipeRun> {
    const data = await expectStatus(
      'runRecipe',
      200,
      requestRunRecipe(request as RunRecipeRequestDto, init(undefined)),
    );
    return data as RecipeRun;
  }

  async getRecipeRun(runId: string): Promise<RecipeRun> {
    const data = await expectStatus(
      'getRecipeRun',
      200,
      requestGetRecipeRun(runId, init(undefined)),
    );
    return data as RecipeRun;
  }

  async cancelRecipeRun(runId: string): Promise<void> {
    await expectStatus('cancelRecipeRun', 204, requestCancelRecipeRun(runId, init(undefined)));
  }

  async readAudioTags(locations: readonly FileLocation[]): Promise<AudioTags[]> {
    const data = await expectStatus(
      'readAudioTags',
      200,
      requestReadAudioTags({ locations: [...locations] }, init(undefined)),
    );
    // The server leaves absent tags out; the generated type also allows null.
    return data as AudioTags[];
  }

  extractAudioCover(location: FileLocation): Promise<FileLocation> {
    return expectStatus(
      'extractAudioCover',
      200,
      requestExtractAudioCover({ location }, init(undefined)),
    );
  }

  exportSettings(
    sections: readonly SettingsSection[],
    folder: FileLocation,
  ): Promise<FileLocation> {
    return expectStatus(
      'exportSettings',
      200,
      requestExportSettings({ sections: [...sections], folder }, init(undefined)),
    );
  }

  previewSettingsImport(file: FileLocation): Promise<SettingsSectionPreview[]> {
    return expectStatus(
      'previewSettingsImport',
      200,
      requestPreviewSettingsImport({ file }, init(undefined)),
    );
  }

  async importSettings(
    file: FileLocation,
    choices: readonly SettingsImportChoice[],
  ): Promise<void> {
    await expectStatus(
      'importSettings',
      204,
      requestImportSettings({ file, choices: [...choices] }, init(undefined)),
    );
  }

  listSettingsBackups(): Promise<SettingsBackup[]> {
    return expectStatus('listSettingsBackups', 200, requestListSettingsBackups(init(undefined)));
  }

  async restoreSettingsBackup(id: string): Promise<void> {
    await expectStatus(
      'restoreSettingsBackup',
      204,
      requestRestoreSettingsBackup({ id }, init(undefined)),
    );
  }

  async createSharedLink(sources: readonly Location[], minutes: number): Promise<SharedLink> {
    const link = await expectStatus(
      'createSharedLink',
      201,
      requestSharedLink({ locations: [...sources], expiresInSeconds: minutes * 60 }),
    );
    return toSharedLink(link);
  }

  async listSharedLinks(): Promise<SharedLink[]> {
    const listed = await expectStatus('listSharedLinks', 200, requestSharedLinks());
    return listed.links.map(toSharedLink);
  }

  async revokeSharedLink(id: string): Promise<void> {
    await expectStatus('revokeSharedLink', 204, requestSharedLinkRevocation(id));
  }

  shareWithSystem(): Promise<never> {
    return Promise.reject(desktopHostRequiredError());
  }

  startLanShare(): Promise<never> {
    return lanUnavailable();
  }

  listLanShares(): Promise<never> {
    return lanUnavailable();
  }

  stopLanShare(): Promise<never> {
    return lanUnavailable();
  }

  lanStatus(): Promise<never> {
    return lanUnavailable();
  }

  configureLan(): Promise<never> {
    return lanUnavailable();
  }

  openLanPairing(): Promise<never> {
    return lanUnavailable();
  }

  closeLanPairing(): Promise<never> {
    return lanUnavailable();
  }

  pairLanDevice(): Promise<never> {
    return lanUnavailable();
  }

  updateLanPeer(): Promise<never> {
    return lanUnavailable();
  }

  removeLanPeer(): Promise<never> {
    return lanUnavailable();
  }

  sendToLanDevice(): Promise<never> {
    return lanUnavailable();
  }

  acceptLanOffer(): Promise<never> {
    return lanUnavailable();
  }

  declineLanOffer(): Promise<never> {
    return lanUnavailable();
  }

  createVault(path: string, password: string): Promise<VaultStatus> {
    return expectStatus(
      'createVault',
      200,
      requestCreateVaultCall({ path, password }, init(undefined)),
    );
  }

  unlockVault(path: string, password: string): Promise<VaultStatus> {
    return expectStatus(
      'unlockVault',
      200,
      requestUnlockVaultCall({ path, password }, init(undefined)),
    );
  }

  async probeVaultFile(path: string): Promise<boolean> {
    const found = await expectStatus(
      'probeVaultFile',
      200,
      requestProbeVaultFileCall({ path }, init(undefined)),
    );
    return found.exists;
  }

  async changeVaultPassword(currentPassword: string, newPassword: string): Promise<void> {
    await expectStatus(
      'changeVaultPassword',
      204,
      requestChangeVaultPasswordCall({ currentPassword, newPassword }, init(undefined)),
    );
  }

  unlockVaultWithKeychain(path: string): Promise<VaultStatus> {
    return expectStatus(
      'unlockVaultWithKeychain',
      200,
      requestUnlockVaultWithKeychainCall({ path }, init(undefined)),
    );
  }

  setVaultKeychain(enabled: boolean): Promise<VaultStatus> {
    return expectStatus(
      'setVaultKeychain',
      200,
      requestSetVaultKeychainCall({ enabled }, init(undefined)),
    );
  }

  previewVaultImport(content: string): Promise<VaultImportPreview> {
    return expectStatus(
      'previewVaultImport',
      200,
      requestPreviewVaultImportCall({ content }, init(undefined)),
    );
  }

  async importIntoVault(content: string): Promise<number> {
    const result = await expectStatus(
      'importIntoVault',
      200,
      requestImportIntoVaultCall({ content }, init(undefined)),
    );
    return result.added;
  }

  lockVault(): Promise<VaultStatus> {
    return expectStatus('lockVault', 200, requestLockVaultCall(init(undefined)));
  }

  setVaultIdleMinutes(idleMinutes: number): Promise<VaultStatus> {
    return expectStatus(
      'setVaultSettings',
      200,
      requestSetVaultSettingsCall({ idleMinutes }, init(undefined)),
    );
  }

  async reloadVault(): Promise<void> {
    await expectStatus('reloadVault', 204, requestReloadVaultCall(init(undefined)));
  }

  async searchVaultItems(query: string, signal?: AbortSignal): Promise<VaultItemSummary[]> {
    const data = await expectStatus(
      'searchVaultItems',
      200,
      requestSearchVaultItemsCall({ query }, init(signal)),
    );
    return data.items;
  }

  getVaultItem(id: string, signal?: AbortSignal): Promise<VaultItem> {
    return expectStatus('getVaultItem', 200, requestGetVaultItemCall({ id }, init(signal)));
  }

  saveVaultItem(draft: VaultItemDraft): Promise<VaultItem> {
    return expectStatus('saveVaultItem', 200, requestSaveVaultItemCall(draft, init(undefined)));
  }

  async deleteVaultItem(id: string): Promise<void> {
    await expectStatus('deleteVaultItem', 204, requestDeleteVaultItemCall({ id }, init(undefined)));
  }

  async revealVaultSecret(id: string, target: VaultSecretTarget): Promise<string> {
    const data = await expectStatus(
      'revealVaultSecret',
      200,
      requestRevealVaultSecretCall({ id, target }, init(undefined)),
    );
    return data.value;
  }

  setVaultRecoveryCodeUsed(id: string, index: number, used: boolean): Promise<VaultItem> {
    return expectStatus(
      'setVaultRecoveryCodeUsed',
      200,
      requestSetVaultRecoveryCodeUsedCall({ id, index, used }, init(undefined)),
    );
  }

  getVaultTotpCode(id: string): Promise<VaultTotpCode> {
    return expectStatus(
      'getVaultTotpCode',
      200,
      requestGetVaultTotpCodeCall({ id }, init(undefined)),
    );
  }

  async generateVaultPassword(options: VaultPasswordOptions): Promise<string> {
    const data = await expectStatus(
      'generateVaultPassword',
      200,
      requestGenerateVaultPasswordCall(options, init(undefined)),
    );
    return data.value;
  }

  copyVaultSecret(value: string): Promise<void> {
    return copyWebClipboard(value);
  }

  clearVaultSecret(value: string): Promise<void> {
    return clearWebClipboard(value);
  }

  async getNotesSetup(signal?: AbortSignal): Promise<NotesSetup> {
    return expectStatus('getNotesSetup', 200, requestNotesSetup(init(signal)));
  }

  async setNotesRoot(location: Location, signal?: AbortSignal): Promise<NotesSetup> {
    return expectStatus('setNotesRoot', 200, requestNotesRootSet({ location }, init(signal)));
  }

  async searchNotes(request: SearchNotesRequest, signal?: AbortSignal): Promise<NotesSearchResult> {
    return expectStatus(
      'searchNotes',
      200,
      requestNotesSearch(
        {
          query: request.query,
          ...(request.workspaceId === undefined ? {} : { workspaceId: request.workspaceId }),
          ...(request.limit === undefined ? {} : { limit: request.limit }),
        },
        init(signal),
      ),
    );
  }

  async readNote(path: string, signal?: AbortSignal): Promise<Note> {
    return expectStatus('readNote', 200, requestNoteRead({ path }, init(signal)));
  }

  /** Drafting follows the terminal, which only exists in the desktop host. */
  draftNote(_request: DraftNoteRequest, _signal?: AbortSignal): Promise<NoteDraft> {
    return Promise.reject(desktopHostRequiredError());
  }

  async getNotesPreferences(signal?: AbortSignal): Promise<NotesPreferences> {
    return expectStatus('getNotesPreferences', 200, requestNotesPreferences(init(signal)));
  }

  async setNotesPreferences(
    preferences: NotesPreferences,
    signal?: AbortSignal,
  ): Promise<NotesPreferences> {
    return expectStatus(
      'setNotesPreferences',
      200,
      requestNotesPreferencesSet(preferences, init(signal)),
    );
  }

  async getNoteBacklinks(location: Location, signal?: AbortSignal): Promise<NoteBacklinks> {
    return expectStatus('getNoteBacklinks', 200, requestNoteBacklinks({ location }, init(signal)));
  }

  async previewNoteRename(
    from: Location,
    to: Location,
    signal?: AbortSignal,
  ): Promise<NoteRenamePreview> {
    return expectStatus(
      'previewNoteRename',
      200,
      requestNoteRenamePreview({ from, to }, init(signal)),
    );
  }

  async renameNote(
    from: Location,
    to: Location,
    token: string,
    signal?: AbortSignal,
  ): Promise<Operation> {
    return operationFromDto(
      await expectStatus('renameNote', 200, requestNoteRename({ from, to, token }, init(signal))),
    );
  }

  async listNotes(signal?: AbortSignal): Promise<NoteList> {
    return expectStatus('listNotes', 200, requestNoteList(init(signal)));
  }

  async openDailyNote(date: string, signal?: AbortSignal): Promise<NoteTarget> {
    return expectStatus('openDailyNote', 200, requestDailyNote({ date }, init(signal)));
  }

  async captureNote(text: string, date: string, signal?: AbortSignal): Promise<NoteTarget> {
    return expectStatus('captureNote', 200, requestNoteCapture({ text, date }, init(signal)));
  }

  async saveNoteAttachment(
    note: Location,
    dataBase64: string,
    signal?: AbortSignal,
  ): Promise<NoteAttachment> {
    return expectStatus(
      'saveNoteAttachment',
      200,
      requestNoteAttachment({ note, dataBase64 }, init(signal)),
    );
  }

  /** A browser has no window of its own to open. */
  openQuickCapture(): Promise<boolean> {
    return Promise.resolve(false);
  }

  closeQuickCapture(): Promise<void> {
    globalThis.close();
    return Promise.resolve();
  }

  async listFileTemplates(signal?: AbortSignal): Promise<FileTemplateEntry[]> {
    const data = await expectStatus('listFileTemplates', 200, requestFileTemplates(init(signal)));
    return data as FileTemplateEntry[];
  }

  async updateSettings(settings: Settings, signal?: AbortSignal): Promise<Settings> {
    const data = await expectStatus(
      'updateSettings',
      200,
      requestSettingsUpdate(settingsToDto(settings), init(signal)),
    );
    return settingsFromDto(data);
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
    const response = await requestWorkspaces(init(signal));
    return response.data;
  }

  async startWorkspace(
    workspaceId?: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const data = await expectStatus(
      'startWorkspace',
      200,
      requestWorkspaceStart(workspaceId === undefined ? undefined : { workspaceId }, init(signal)),
    );
    return workspaceProjectionFromDto(data, { redirectSessionOnlyTabs: true });
  }

  async createWorkspace(
    request: CreateWorkspaceRequest,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const data = await expectStatus(
      'createWorkspace',
      201,
      requestWorkspaceCreation(request, init(signal)),
    );
    return workspaceProjectionFromDto(data);
  }

  async getWorkspace(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection> {
    const data = await expectStatus(
      'getWorkspace',
      200,
      requestWorkspace(workspaceId, init(signal)),
    );
    return workspaceProjectionFromDto(data, { redirectSessionOnlyTabs: true });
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
      init(signal),
    );
  }

  async openWorkspace(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const data = await expectStatus(
      'openWorkspace',
      200,
      requestWorkspaceOpen(workspaceId, init(signal)),
    );
    return workspaceProjectionFromDto(data, { redirectSessionOnlyTabs: true });
  }

  async dispatchWorkspaceCommand(
    command: WorkspaceCommand,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    const data = await expectStatus(
      'applyWorkspaceCommand',
      200,
      requestWorkspaceCommand(command.workspaceId, command, init(signal)),
    );
    return workspaceProjectionFromDto(data);
  }

  async navigatePane(request: NavigateRequest, signal?: AbortSignal): Promise<DirectorySnapshot> {
    const data = await expectStatus('navigatePane', 200, requestNavigation(request, init(signal)));
    return directorySnapshotFromDto(data);
  }

  async listDirectory(
    request: ListDirectoryRequest,
    signal?: AbortSignal,
  ): Promise<DirectorySnapshot> {
    const response = await requestDirectory(request, init(signal));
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
    const data = await expectStatus(
      'listDirectoryChildren',
      200,
      requestDirectoryChildren({ location, showHidden }, init(signal)),
    );
    return data.map(entrySummaryFromDto);
  }

  async getEntryMetadata(
    request: EntryMetadataRequest,
    signal?: AbortSignal,
  ): Promise<EntryMetadata> {
    const data = await expectStatus(
      'getEntryMetadata',
      200,
      requestEntryMetadata(request, init(signal)),
    );
    return entryMetadataFromDto(data);
  }

  async setDirectoryWatches(
    request: SetDirectoryWatchesRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'setDirectoryWatches',
      204,
      requestDirectoryWatches({ ...request, locations: [...request.locations] }, init(signal)),
    );
  }

  async setPaneActivity(request: SetPaneActivityRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('setPaneActivity', 204, requestPaneActivity(request, init(signal)));
  }

  async readFileRange(
    request: ReadFileRangeRequest,
    signal?: AbortSignal,
  ): Promise<FileRangeChunk> {
    return expectStatus('readFileRange', 200, requestReadFileRange(request, init(signal)));
  }

  async previewGeoConversion(
    locations: readonly FileLocation[],
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<GeoConversionReport[]> {
    const data = await expectStatus(
      'previewGeoConversion',
      200,
      requestPreviewGeoConversion(
        { locations: [...locations], targetFormat: format, csvWkt },
        init(signal),
      ),
    );
    return data.reports;
  }

  async previewGeoMinify(
    location: FileLocation,
    minify: GeoMinify,
    signal?: AbortSignal,
  ): Promise<GeoMinifyPreview> {
    const data = await expectStatus(
      'previewGeoMinify',
      200,
      requestPreviewGeoMinify({ location, minify }, init(signal)),
    );
    return data as unknown as GeoMinifyPreview;
  }

  async convertGeoText(
    text: string,
    format: GeoTargetFormat,
    csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<{ content: string; extension: string; notes: GeoMessage[] }> {
    return expectStatus(
      'convertGeoText',
      200,
      requestConvertGeoText({ text, targetFormat: format, csvWkt }, init(signal)),
    );
  }

  async parseGeoText(text: string, signal?: AbortSignal): Promise<GeoDocument> {
    const data = await expectStatus(
      'parseGeoText',
      200,
      requestParseGeoText({ text }, init(signal)),
    );
    return data as unknown as GeoDocument;
  }

  async readGeoFile(
    location: FileLocation,
    signal?: AbortSignal,
    options?: GeoReadOptions,
  ): Promise<GeoDocument> {
    const data = await expectStatus(
      'readGeoFile',
      200,
      requestGeoFile({ location, ...options }, init(signal)),
    );
    return data as unknown as GeoDocument;
  }

  async geocodePlaces(query: string, signal?: AbortSignal): Promise<GeocodeResponse> {
    const data = await expectStatus(
      'geocodePlaces',
      200,
      requestGeocodePlaces({ query }, init(signal)),
    );
    return data as unknown as GeocodeResponse;
  }

  async readImageGps(
    locations: readonly FileLocation[],
    signal?: AbortSignal,
  ): Promise<ImageGpsEntry[]> {
    const data = await expectStatus(
      'readImageGps',
      200,
      requestImageGps({ locations: [...locations] }, init(signal)),
    );
    return data.entries;
  }

  async readImageSummaries(
    locations: readonly FileLocation[],
    signal?: AbortSignal,
  ): Promise<ImageSummary[]> {
    const data = await expectStatus(
      'readImageSummaries',
      200,
      requestImageSummaries({ locations: [...locations] }, init(signal)),
    );
    return data.entries;
  }

  async readPhotoCulling(
    locations: readonly FileLocation[],
    signal?: AbortSignal,
  ): Promise<PhotoCulling[]> {
    const data = await expectStatus(
      'readPhotoCulling',
      200,
      requestPhotoCulling({ locations: [...locations] }, init(signal)),
    );
    return data.items;
  }

  async readImageMetadata(location: Location, signal?: AbortSignal): Promise<ImageMetadata> {
    return expectStatus('readImageMetadata', 200, requestImageMetadata({ location }, init(signal)));
  }

  async inspectAttributes(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectAttributesResult> {
    return expectStatus(
      'inspectAttributes',
      200,
      requestInspectAttributes({ sources: [...locations] }, init(signal)),
    );
  }

  async diffRows(
    windowId: string,
    start: number,
    count: number,
    signal?: AbortSignal,
  ): Promise<readonly DiffRow[]> {
    const response = await expectStatus(
      'diffRows',
      200,
      requestDiffRows({ windowId, start, count }, init(signal)),
    );
    return response.rows as readonly DiffRow[];
  }

  async closeDiff(windowId: string): Promise<void> {
    await expectStatus('closeDiff', 204, requestCloseDiff({ windowId }));
  }

  async diffFiles(
    left: Location,
    right: Location,
    options?: FileDiffOptions,
    signal?: AbortSignal,
  ): Promise<FileDiffResult> {
    return expectStatus(
      'diffFiles',
      200,
      requestDiffFiles(
        {
          left,
          right,
          ignoreWhitespace: options?.ignoreWhitespace ?? false,
          ignoreCase: options?.ignoreCase ?? false,
          ...(options?.fromOffset === undefined ? {} : { fromOffset: options.fromOffset }),
        },
        init(signal),
      ),
    );
  }

  async inspectSplitSet(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectSplitSetResult> {
    return expectStatus(
      'inspectSplitSet',
      200,
      requestInspectSplitSet({ locations: [...locations] }, init(signal)),
    );
  }

  async previewAttributeChange(
    locations: readonly Location[],
    recursive: boolean,
    scope: AttributeScope,
    signal?: AbortSignal,
  ): Promise<AttributeChangePreview> {
    return expectStatus(
      'previewAttributeChange',
      200,
      requestPreviewAttributeChange({ sources: [...locations], recursive, scope }, init(signal)),
    );
  }

  async resolveMetadataTokens(
    request: ResolveMetadataTokensRequest,
    signal?: AbortSignal,
  ): Promise<ResolveMetadataTokensResult> {
    return expectStatus(
      'resolveMetadataTokens',
      200,
      requestMetadataTokens(
        { locations: [...request.locations], tokens: [...request.tokens] },
        init(signal),
      ),
    );
  }

  async mapTileUrlTemplate(): Promise<string> {
    // Built by hand: `URL` would percent-encode the {z}/{x}/{y} placeholders.
    const token = await mediaTokenFor('/api/v1/map/tiles');
    const query =
      token !== undefined && token.length > 0 ? `?token=${encodeURIComponent(token)}` : '';
    return `${resolveBaseUrl()}/api/v1/map/tiles/{z}/{x}/{y}${query}`;
  }

  async mediaUrl(location: FileLocation, _signal?: AbortSignal): Promise<string> {
    const token = await mediaTokenFor('/api/v1/media', locationParameter(location));
    return buildMediaUrl(resolveBaseUrl(), location, token);
  }

  async describeVideo(location: FileLocation, signal?: AbortSignal): Promise<VideoDescription> {
    return expectStatus('describeVideo', 200, requestVideoDescription({ location }, init(signal)));
  }

  async readVideoSubtitle(
    request: ReadVideoSubtitleRequest,
    signal?: AbortSignal,
  ): Promise<string> {
    const document = await expectStatus(
      'readVideoSubtitle',
      200,
      requestVideoSubtitle(request, init(signal)),
    );
    return document.vtt;
  }

  async readVideoSegment(
    location: FileLocation,
    segment: VideoSegment,
    signal?: AbortSignal,
  ): Promise<ArrayBuffer> {
    // The media token for this file also opens its parts.
    const token = await mediaTokenFor('/api/v1/media', locationParameter(location));
    return fetchVideoSegment(
      buildVideoSegmentUrl(resolveBaseUrl(), location, segment, token),
      signal,
    );
  }

  downloadUrl(location: FileLocation): Promise<string> {
    return downloadUrl(location);
  }

  downloadZipUrl(locations: readonly FileLocation[]): Promise<string> {
    return downloadZipUrl(locations);
  }

  uploadFile(directory: FileLocation, file: File, options?: UploadFileOptions): Promise<Operation> {
    return uploadFileInChunks(directory, file, options);
  }

  async openDocxPreview(
    request: OpenDocxPreviewRequest,
    signal?: AbortSignal,
  ): Promise<DocxPreview> {
    return expectStatus('openDocxPreview', 200, requestDocxPreviewOpen(request, init(signal)));
  }

  async readDocxPreviewResource(
    request: ReadDocxPreviewResourceRequest,
    signal?: AbortSignal,
  ): Promise<DocxPreviewResource> {
    return expectStatus(
      'readDocxPreviewResource',
      200,
      requestDocxPreviewResource(request, init(signal)),
    );
  }

  async closeDocxPreview(request: DocxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('closeDocxPreview', 204, requestDocxPreviewClose(request, init(signal)));
  }

  async openPptxPreview(
    request: OpenPptxPreviewRequest,
    signal?: AbortSignal,
  ): Promise<PptxPreview> {
    return expectStatus('openPptxPreview', 200, requestPptxPreviewOpen(request, init(signal)));
  }

  async readPptxPreviewPdf(
    request: ReadPptxPreviewPdfRequest,
    signal?: AbortSignal,
  ): Promise<FileRangeChunk> {
    return expectStatus('readPptxPreviewPdf', 200, requestPptxPreviewPdf(request, init(signal)));
  }

  async closePptxPreview(request: PptxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('closePptxPreview', 204, requestPptxPreviewClose(request, init(signal)));
  }

  async openStructuredView(
    request: OpenStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    return expectStatus(
      'openStructuredView',
      200,
      requestOpenStructuredView(request, init(signal)),
    );
  }

  async getStructuredViewStatus(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<StructuredViewStatus> {
    return expectStatus(
      'getStructuredViewStatus',
      200,
      requestStructuredViewStatus(request, init(signal)),
    );
  }

  async updateStructuredView(
    request: UpdateStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    return expectStatus(
      'updateStructuredView',
      200,
      requestStructuredViewUpdate(request, init(signal)),
    );
  }

  async readStructuredRows(
    request: ReadStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRows> {
    return expectStatus('readStructuredRows', 200, requestStructuredRows(request, init(signal)));
  }

  async readStructuredJsonWindow(
    request: ReadStructuredJsonWindowRequest,
    signal?: AbortSignal,
  ): Promise<StructuredJsonWindow> {
    return expectStatus(
      'readStructuredJsonWindow',
      200,
      requestStructuredJsonWindow(request, init(signal)),
    );
  }

  async searchStructuredRows(
    request: SearchStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRowSearch> {
    return expectStatus(
      'searchStructuredRows',
      200,
      requestStructuredRowSearch(request, init(signal)),
    );
  }

  async closeStructuredView(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'closeStructuredView',
      204,
      requestStructuredViewClose(request, init(signal)),
    );
  }

  async openSqliteView(request: OpenSqliteViewRequest, signal?: AbortSignal): Promise<SqliteView> {
    return expectStatus('openSqliteView', 200, requestOpenSqliteView(request, init(signal)));
  }

  async querySqliteView(
    request: QuerySqliteViewRequest,
    signal?: AbortSignal,
  ): Promise<SqliteQueryResult> {
    return expectStatus('querySqliteView', 200, requestQuerySqliteView(request, init(signal)));
  }

  async closeSqliteView(request: SqliteViewSessionRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('closeSqliteView', 204, requestCloseSqliteView(request, init(signal)));
  }

  async loadEditableFile(
    request: LoadEditableFileRequest,
    signal?: AbortSignal,
  ): Promise<EditableFile> {
    return expectStatus('loadEditableFile', 200, requestLoadEditableFile(request, init(signal)));
  }

  async calculate(expression: string, signal?: AbortSignal): Promise<string> {
    const { result } = await expectStatus(
      'calculate',
      200,
      requestCalculate({ expression }, init(signal)),
    );
    return result;
  }

  createFavicon(request: CreateFaviconRequest, signal?: AbortSignal): Promise<CreateFaviconResult> {
    return expectStatus('createFavicon', 200, requestCreateFavicon(request, init(signal)));
  }

  async createFileWithContent(
    location: Location,
    dataBase64: string,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'createFileWithContent',
      204,
      requestCreateFileWithContent({ location, dataBase64 }, init(signal)),
    );
  }

  async saveEditableFile(
    request: SaveEditableFileRequest,
    signal?: AbortSignal,
  ): Promise<EditableFileSave> {
    return expectStatus('saveEditableFile', 200, requestSaveEditableFile(request, init(signal)));
  }

  async searchInFile(
    request: SearchInFileRequest,
    signal?: AbortSignal,
  ): Promise<SearchInFileResult> {
    return expectStatus('searchInFile', 200, requestSearchInFile(request, init(signal)));
  }

  async calculateFolderSize(
    request: CalculateFolderSizeRequest,
    signal?: AbortSignal,
  ): Promise<CalculateFolderSizeResult> {
    return expectStatus(
      'calculateFolderSize',
      200,
      requestFolderSizeCalculation(request, init(signal)),
    );
  }

  async validateRenameBatch(
    request: ValidateRenameBatchRequest,
    signal?: AbortSignal,
  ): Promise<ValidateRenameBatchResult> {
    return expectStatus(
      'validateRenameBatch',
      200,
      requestValidateRenameBatch(request, init(signal)),
    );
  }

  async createShareLink(request: CreateShareLinkRequest, signal?: AbortSignal): Promise<ShareLink> {
    return expectStatus('createShareLink', 200, requestShareLink(request, init(signal)));
  }

  async restorePreviousVersion(target: PreviousVersionTarget, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'restorePreviousVersion',
      204,
      requestPreviousVersionRestore(target, init(signal)),
    );
  }

  async openPreviousVersion(
    target: PreviousVersionTarget,
    signal?: AbortSignal,
  ): Promise<EntrySummary> {
    const data = await expectStatus(
      'openPreviousVersion',
      200,
      requestPreviousVersionOpen(target, init(signal)),
    );
    return entrySummaryFromDto(data);
  }

  async savePreviousVersionCopy(
    target: PreviousVersionTarget,
    signal?: AbortSignal,
  ): Promise<SavedVersionCopy> {
    return expectStatus(
      'savePreviousVersionCopy',
      200,
      requestPreviousVersionCopy(target, init(signal)),
    );
  }

  async previousVersions(
    request: PreviousVersionsRequest,
    signal?: AbortSignal,
  ): Promise<PreviousVersionsResult> {
    return expectStatus('previousVersions', 200, requestPreviousVersions(request, init(signal)));
  }

  async archiveSummary(
    request: ArchiveSummaryRequest,
    signal?: AbortSignal,
  ): Promise<ArchiveSummaryResult> {
    return expectStatus('archiveSummary', 200, requestArchiveSummary(request, init(signal)));
  }

  async discoverApplicationUninstallCandidates(
    request: DiscoverApplicationUninstallCandidatesRequest,
    signal?: AbortSignal,
  ): Promise<DiscoverApplicationUninstallCandidatesResult> {
    return expectStatus(
      'discoverApplicationUninstallCandidates',
      200,
      requestApplicationUninstallDiscovery(request, init(signal)),
    );
  }

  async removeApplicationDockIcon(
    request: RemoveApplicationDockIconRequest,
    signal?: AbortSignal,
  ): Promise<RemoveApplicationDockIconResult> {
    return expectStatus(
      'removeApplicationDockIcon',
      200,
      requestApplicationDockIconRemoval(request, init(signal)),
    );
  }

  async gitFileHistory(
    request: GitFileHistoryRequest,
    signal?: AbortSignal,
  ): Promise<GitFileHistoryResult> {
    return expectStatus('gitFileHistory', 200, requestGitFileHistory(request, init(signal)));
  }

  async gitRepository(
    request: GitRepositoryRequest,
    signal?: AbortSignal,
  ): Promise<GitRepositoryResult> {
    return expectStatus('gitRepository', 200, requestGitRepository(request, init(signal)));
  }

  async fileTags(request: FileTagsRequest, signal?: AbortSignal): Promise<FileTagsResult> {
    return expectStatus('fileTags', 200, requestFileTags(request, init(signal)));
  }

  async assignFileTag(request: AssignFileTagRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('assignFileTag', 204, requestAssignFileTag(request, init(signal)));
  }

  async listFileTags(signal?: AbortSignal): Promise<ListFileTagsResult> {
    return expectStatus('listFileTags', 200, requestListFileTags(init(signal)));
  }

  async createFileTag(request: CreateFileTagRequest, signal?: AbortSignal): Promise<FileTag> {
    return expectStatus('createFileTag', 200, requestCreateFileTag(request, init(signal)));
  }

  async updateFileTag(request: UpdateFileTagRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('updateFileTag', 204, requestUpdateFileTag(request, init(signal)));
  }

  async deleteFileTag(request: DeleteFileTagRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('deleteFileTag', 204, requestDeleteFileTag(request, init(signal)));
  }

  async gitFileDiff(request: GitFileDiffRequest, signal?: AbortSignal): Promise<GitFileDiffResult> {
    return expectStatus('gitFileDiff', 200, requestGitFileDiff(request, init(signal)));
  }

  async gitStage(request: GitStageRequest, signal?: AbortSignal): Promise<void> {
    const data = { locations: [...request.locations], staged: request.staged };
    await expectStatus('gitStage', 204, requestGitStage(data, init(signal)));
  }

  async gitDiscard(request: GitDiscardRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus('gitDiscard', 204, requestGitDiscard(request, init(signal)));
  }

  async gitStaged(request: GitStagedRequest, signal?: AbortSignal): Promise<GitStagedResult> {
    return expectStatus('gitStaged', 200, requestGitStaged(request, init(signal)));
  }

  async switchGitBranch(
    request: SwitchGitBranchRequest,
    signal?: AbortSignal,
  ): Promise<SwitchGitBranchResult> {
    return expectStatus('switchGitBranch', 200, requestSwitchGitBranch(request, init(signal)));
  }

  async startOperation(request: StartOperationRequest, signal?: AbortSignal): Promise<Operation> {
    const { destinations, archiveCompressionLevel, archiveOptions, ...rest } = request;
    const data = await expectStatus(
      'startOperation',
      201,
      requestOperationStart(
        {
          ...rest,
          sources: [...rest.sources],
          ...(destinations === undefined ? {} : { destinations: [...destinations] }),
          ...(archiveCompressionLevel === undefined ? {} : { archiveCompressionLevel }),
          ...(archiveOptions === undefined ? {} : { archiveOptions }),
        },
        init(signal),
      ),
    );
    return operationFromDto(data);
  }

  async getLinkOptions(request: LinkOptionsRequest, signal?: AbortSignal): Promise<LinkOptions> {
    return expectStatus('getLinkOptions', 200, requestLinkOptions(request, init(signal)));
  }

  async findTransferConflicts(
    sources: readonly FileLocation[],
    destination: FileLocation,
    signal?: AbortSignal,
  ): Promise<TransferConflicts> {
    return expectStatus(
      'findTransferConflicts',
      200,
      requestFindTransferConflicts({ sources: [...sources], destination }, init(signal)),
    );
  }

  async resolveLinkTarget(location: FileLocation, signal?: AbortSignal): Promise<EntrySummary> {
    const data = await expectStatus(
      'resolveLinkTarget',
      200,
      requestResolveLinkTarget({ location }, init(signal)),
    );
    return entrySummaryFromDto(data);
  }

  async listOperations(signal?: AbortSignal): Promise<Operation[]> {
    const response = await requestOperations(undefined, init(signal));
    return response.data.operations.map(operationFromDto);
  }

  async listInterruptedTransfers(signal?: AbortSignal): Promise<InterruptedTransfers> {
    return expectStatus('listInterruptedTransfers', 200, requestInterruptedTransfers(init(signal)));
  }

  async restartInterruptedTransfer(
    operationId: OperationId,
    options?: { readonly resume?: boolean },
    signal?: AbortSignal,
  ): Promise<Operation> {
    const data = await expectStatus(
      'restartInterruptedTransfer',
      201,
      requestInterruptedTransferRestart(
        operationId,
        options?.resume === true ? { resume: true } : undefined,
        init(signal),
      ),
    );
    return operationFromDto(data);
  }

  async discardInterruptedTransfer(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'discardInterruptedTransfer',
      204,
      requestInterruptedTransferDiscard(operationId, init(signal)),
    );
  }

  async cancelOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await expectStatus('cancelOperation', 204, requestOperationCancel(operationId, init(signal)));
  }

  async undoOperation(operationId: OperationId, signal?: AbortSignal): Promise<Operation> {
    const data = await expectStatus(
      'undoOperation',
      201,
      requestOperationUndo(operationId, init(signal)),
    );
    return operationFromDto(data);
  }

  async pauseOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await expectStatus('pauseOperation', 204, requestOperationPause(operationId, init(signal)));
  }

  async resumeOperation(operationId: OperationId, signal?: AbortSignal): Promise<void> {
    await expectStatus('resumeOperation', 204, requestOperationResume(operationId, init(signal)));
  }

  async resolveConflict(request: ResolveConflictRequest, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'resolveConflict',
      204,
      requestConflictResolution(
        request.operationId,
        { resolution: request.resolution, applyToAllSimilar: request.applyToAllSimilar },
        init(signal),
      ),
    );
  }

  async startSearch(request: StartSearchRequest, signal?: AbortSignal): Promise<StartSearchResult> {
    const data = await expectStatus(
      'startSearch',
      201,
      requestSearchStart(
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
        init(signal),
      ),
    );
    return {
      searchId: data.searchId,
      location: data.location,
      limitations: data.limitations,
      executionMode: data.executionMode,
      ...(data.semanticResults === undefined || data.semanticResults.length === 0
        ? {}
        : { semanticResults: data.semanticResults }),
      ...(data.semanticCoverage == null ? {} : { semanticCoverage: data.semanticCoverage }),
    };
  }

  async cancelSearch(searchId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('cancelSearch', 204, requestSearchCancel(searchId, init(signal)));
  }

  async startComparison(
    request: StartComparisonRequest,
    signal?: AbortSignal,
  ): Promise<StartComparisonResult> {
    const data = await expectStatus(
      'startComparison',
      201,
      requestComparisonStart(
        {
          workspaceId: request.workspaceId,
          left: request.left,
          right: request.right,
          criteria: request.criteria,
          ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
          ...(request.caseInsensitive === undefined
            ? {}
            : { caseInsensitive: request.caseInsensitive }),
          ...(request.timestampToleranceSeconds === undefined
            ? {}
            : { timestampToleranceSeconds: request.timestampToleranceSeconds }),
          ...(request.ignoreHourShift === undefined
            ? {}
            : { ignoreHourShift: request.ignoreHourShift }),
        },
        init(signal),
      ),
    );
    return { comparisonId: data.comparisonId };
  }

  async getComparison(
    comparisonId: string,
    options?: { offset?: number; limit?: number; differencesOnly?: boolean },
    signal?: AbortSignal,
  ): Promise<ComparisonPage> {
    const data = await expectStatus(
      'getComparison',
      200,
      requestComparisonGet(
        comparisonId,
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
          ...(options?.differencesOnly === undefined
            ? {}
            : { differencesOnly: options.differencesOnly }),
        },
        init(signal),
      ),
    );
    return comparisonPageFromDto(data);
  }

  async cancelComparison(comparisonId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'cancelComparison',
      204,
      requestComparisonCancel(comparisonId, init(signal)),
    );
  }

  async startChecksums(
    request: StartChecksumRequest,
    signal?: AbortSignal,
  ): Promise<StartChecksumResult> {
    const data = await expectStatus(
      'startChecksums',
      201,
      requestChecksumStart(
        {
          workspaceId: request.workspaceId,
          entries: request.entries,
          algorithms: request.algorithms,
        },
        init(signal),
      ),
    );
    return { jobId: data.jobId };
  }

  async getChecksums(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<ChecksumPage> {
    const data = await expectStatus(
      'getChecksums',
      200,
      requestChecksumGet(
        jobId,
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
        },
        init(signal),
      ),
    );
    return checksumPageFromDto(data);
  }

  async cancelChecksums(jobId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('cancelChecksums', 204, requestChecksumCancel(jobId, init(signal)));
  }

  async renderChecksumFile(
    jobId: string,
    algorithm: ChecksumAlgorithm,
    signal?: AbortSignal,
  ): Promise<ChecksumFile> {
    const data = await expectStatus(
      'renderChecksumFile',
      200,
      requestChecksumFileRender(jobId, { algorithm }, init(signal)),
    );
    return { suggestedName: data.suggestedName, content: data.content };
  }

  async saveChecksumFile(
    jobId: string,
    request: SaveChecksumFileRequest,
    signal?: AbortSignal,
  ): Promise<SavedChecksumFile> {
    const data = await expectStatus(
      'saveChecksumFile',
      201,
      requestChecksumFileSave(
        jobId,
        {
          destination: request.destination,
          algorithm: request.algorithm,
          ...(request.overwrite === undefined ? {} : { overwrite: request.overwrite }),
        },
        init(signal),
      ),
    );
    return { location: data.location, bytesWritten: data.bytesWritten };
  }

  async verifyChecksumFile(
    jobId: string,
    content: string,
    signal?: AbortSignal,
  ): Promise<VerificationReport> {
    const data = await expectStatus(
      'verifyChecksumFile',
      200,
      requestChecksumFileVerify(jobId, { content }, init(signal)),
    );
    return verificationReportFromDto(data);
  }

  async startDuplicateScan(
    request: StartDuplicateScanRequest,
    signal?: AbortSignal,
  ): Promise<StartDuplicateScanResult> {
    const data = await expectStatus(
      'startDuplicateScan',
      201,
      requestDuplicateScanStart(
        {
          workspaceId: request.workspaceId,
          roots: request.roots,
          ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
          ...(request.includeEmptyFiles === undefined
            ? {}
            : { includeEmptyFiles: request.includeEmptyFiles }),
        },
        init(signal),
      ),
    );
    return { scanId: data.scanId };
  }

  async getDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<DuplicatePage> {
    const data = await expectStatus(
      'getDuplicateScan',
      200,
      requestDuplicateScanGet(
        scanId,
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
        },
        init(signal),
      ),
    );
    return duplicatePageFromDto(data);
  }

  async cancelDuplicateScan(scanId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'cancelDuplicateScan',
      204,
      requestDuplicateScanCancel(scanId, init(signal)),
    );
  }

  async startMusicDuplicateScan(
    request: StartMusicDuplicateScanRequest,
    signal?: AbortSignal,
  ): Promise<StartMusicDuplicateScanResult> {
    const data = await expectStatus(
      'startMusicDuplicateScan',
      201,
      requestMusicDuplicateScanStart(
        {
          roots: [...request.roots],
          ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
        },
        init(signal),
      ),
    );
    return { scanId: data.scanId };
  }

  async getMusicDuplicateScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<MusicDuplicatePage> {
    return expectStatus(
      'getMusicDuplicateScan',
      200,
      requestMusicDuplicateScanGet(
        scanId,
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
        },
        init(signal),
      ),
    );
  }

  async cancelMusicDuplicateScan(scanId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'cancelMusicDuplicateScan',
      204,
      requestMusicDuplicateScanCancel(scanId, init(signal)),
    );
  }

  async forgetFolderView(location: FileLocation, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'forgetFolderView',
      204,
      requestFolderViewForget({ location }, init(signal)),
    );
  }

  async startSnapshotJob(
    request: StartSnapshotJobRequest,
    signal?: AbortSignal,
  ): Promise<StartSnapshotJobResult> {
    const data = await expectStatus(
      'startSnapshotJob',
      201,
      requestSnapshotJobStart(request, init(signal)),
    );
    return { jobId: data.jobId };
  }

  async getSnapshotJob(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<SnapshotJobPage> {
    return expectStatus(
      'getSnapshotJob',
      200,
      requestSnapshotJobGet(
        jobId,
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
        },
        init(signal),
      ),
    );
  }

  async cancelSnapshotJob(jobId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('cancelSnapshotJob', 204, requestSnapshotJobCancel(jobId, init(signal)));
  }

  async startLinkDoctorScan(
    request: StartLinkDoctorScanRequest,
    signal?: AbortSignal,
  ): Promise<StartLinkDoctorScanResult> {
    const data = await expectStatus(
      'startLinkDoctorScan',
      201,
      requestLinkDoctorScanStart(
        {
          roots: [...request.roots],
          ...(request.showHidden === undefined ? {} : { showHidden: request.showHidden }),
        },
        init(signal),
      ),
    );
    return { scanId: data.scanId };
  }

  async getLinkDoctorScan(
    scanId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<LinkDoctorPage> {
    return expectStatus(
      'getLinkDoctorScan',
      200,
      requestLinkDoctorScanGet(
        scanId,
        {
          ...(options?.offset === undefined ? {} : { offset: options.offset }),
          ...(options?.limit === undefined ? {} : { limit: options.limit }),
        },
        init(signal),
      ),
    );
  }

  async cancelLinkDoctorScan(scanId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'cancelLinkDoctorScan',
      204,
      requestLinkDoctorScanCancel(scanId, init(signal)),
    );
  }

  async findLinkReplacements(
    request: FindLinkReplacementsRequest,
    signal?: AbortSignal,
  ): Promise<FindLinkReplacementsResult> {
    return expectStatus(
      'findLinkReplacements',
      200,
      requestLinkReplacementsFind({ ...request, roots: [...request.roots] }, init(signal)),
    );
  }

  async generateSyncPlan(
    comparisonId: string,
    request: GenerateSyncPlanRequest,
    signal?: AbortSignal,
  ): Promise<SyncPlan> {
    const data = await expectStatus(
      'generateSyncPlan',
      200,
      requestSyncPlanGenerate(
        comparisonId,
        {
          mode: request.mode,
          include: [...(request.include ?? [])],
          exclude: [...(request.exclude ?? [])],
        },
        init(signal),
      ),
    );
    return syncPlanFromDto(data);
  }

  async applySyncPlan(
    comparisonId: string,
    request: ApplySyncPlanRequest,
    signal?: AbortSignal,
  ): Promise<ApplySyncPlanResult> {
    const data = await expectStatus(
      'applySyncPlan',
      201,
      requestSyncPlanApply(
        comparisonId,
        {
          items: request.items.map(syncPlanItemToDto),
          ...(request.conflictPolicy === undefined
            ? {}
            : { conflictPolicy: request.conflictPolicy }),
        },
        init(signal),
      ),
    );
    return { operationIds: data.operationIds as OperationId[] };
  }

  listActions(signal?: AbortSignal): Promise<ActionDescriptor[]> {
    return requestActions(init(signal)).then((response) => response.data.map(actionFromDto));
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
    const data = await expectStatus(
      'invokeAction',
      200,
      requestActionInvocation(
        request.actionId,
        {
          parameters: (request.parameters ?? null) as InvokeActionRequestDtoParameters,
          context: request.context,
        },
        init(signal),
      ),
    );
    return {
      actionId: data.actionId,
      invoked: data.invoked,
      ...(data.operationId == null ? {} : { operationId: data.operationId }),
    };
  }

  async listPlugins(signal?: AbortSignal): Promise<PluginDescriptor[]> {
    const data = await expectStatus('listPlugins', 200, requestPlugins(init(signal)));
    return data.map((plugin) => ({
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
    const options = init(signal);
    const response = enabled
      ? await requestPluginEnable(pluginId, options)
      : await requestPluginDisable(pluginId, options);
    if (response.status !== 204) throw unexpectedResponseError('setPluginEnabled', response.status);
  }

  async getPluginLogs(pluginId: PluginId, signal?: AbortSignal): Promise<PluginLogEntry[]> {
    const data = await expectStatus(
      'getPluginLogs',
      200,
      requestPluginLogs(pluginId, init(signal)),
    );
    return data.map((entry) => ({ message: entry.message }));
  }

  async renderPluginPreview(
    pluginId: PluginId,
    location: Location,
    signal?: AbortSignal,
  ): Promise<PluginPreviewResult> {
    return expectStatus(
      'renderPluginPreview',
      200,
      requestPluginPreview(pluginId, { location }, init(signal)),
    );
  }

  async getPluginIconThemeAsset(
    pluginId: PluginId,
    assetPath: string,
    signal?: AbortSignal,
  ): Promise<string> {
    return expectStatus(
      'getPluginIconThemeAsset',
      200,
      requestPluginIconThemeAsset(pluginId, { path: assetPath }, init(signal)),
    );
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
    return expectStatus('getLlmDiscoveryStatus', 200, requestLlmDiscoveryStatus(init(signal)));
  }

  async detectLocalLlmServers(signal?: AbortSignal): Promise<DetectedLlmServer[]> {
    return expectStatus('detectLocalLlmServers', 200, requestLocalLlmServers(init(signal)));
  }

  async chooseLlmDiscovery(choice: LlmDiscoveryChoice, signal?: AbortSignal): Promise<void> {
    await expectStatus('chooseLlmDiscovery', 204, requestLlmDiscoveryChoice(choice, init(signal)));
  }

  async listLlmProfilePresets(signal?: AbortSignal): Promise<LlmProfilePreset[]> {
    return expectStatus('listLlmProfilePresets', 200, requestLlmProfilePresets(init(signal)));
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
    return expectStatus(
      'listChatConversations',
      200,
      requestChatConversations(workspaceId, init(signal)),
    );
  }

  async createChatConversation(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return expectStatus(
      'createChatConversation',
      200,
      requestChatConversationCreate(workspaceId, init(signal)),
    );
  }

  async getChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return expectStatus(
      'getChatConversation',
      200,
      requestChatConversation(workspaceId, conversationId, init(signal)),
    );
  }

  async renameChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    title: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return expectStatus(
      'renameChatConversation',
      200,
      requestChatConversationRename(workspaceId, conversationId, { title }, init(signal)),
    );
  }

  async chatFiles(folder: string, signal?: AbortSignal): Promise<ChatFiles> {
    return expectStatus('chatFiles', 200, requestChatFiles({ folder }, init(signal)));
  }

  async chatSkills(
    folder: string | undefined,
    signal?: AbortSignal,
  ): Promise<readonly ChatSkill[]> {
    return expectStatus(
      'chatSkills',
      200,
      requestChatSkills(folder === undefined ? {} : { folder }, init(signal)),
    );
  }

  async listAgentCheckpoints(
    key: string,
    signal?: AbortSignal,
  ): Promise<readonly AgentCheckpoint[]> {
    return expectStatus(
      'listAgentCheckpoints',
      200,
      requestAgentCheckpoints({ key }, init(signal)),
    );
  }

  async getAgentFriction(signal?: AbortSignal): Promise<AgentFrictionReport> {
    return expectStatus('getAgentFriction', 200, requestAgentFriction(init(signal)));
  }

  async listAgentLessons(signal?: AbortSignal): Promise<AgentLessons> {
    return expectStatus('listAgentLessons', 200, requestAgentLessons(init(signal)));
  }

  async rememberAgentLesson(
    request: RememberAgentLessonRequest,
    signal?: AbortSignal,
  ): Promise<AgentLesson> {
    return expectStatus(
      'rememberAgentLesson',
      200,
      requestAgentLessonRemembering(request, init(signal)),
    );
  }

  async setAgentLessonStatus(
    id: string,
    status: AgentLessonStatus,
    signal?: AbortSignal,
  ): Promise<AgentLesson> {
    return expectStatus(
      'setAgentLessonStatus',
      200,
      requestAgentLessonStatus(id, { status }, init(signal)),
    );
  }

  async deleteAgentLesson(id: string, signal?: AbortSignal): Promise<void> {
    await expectStatus('deleteAgentLesson', 204, requestAgentLessonDeletion(id, init(signal)));
  }

  async rewindAgentFiles(
    request: RewindAgentFilesRequest,
    signal?: AbortSignal,
  ): Promise<AgentRewindReport> {
    return expectStatus('rewindAgentFiles', 200, requestAgentFilesRewind(request, init(signal)));
  }

  async forkChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return expectStatus(
      'forkChatConversation',
      200,
      requestChatConversationFork(workspaceId, conversationId, { keep }, init(signal)),
    );
  }

  async rewindChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return expectStatus(
      'rewindChatConversation',
      200,
      requestChatConversationRewind(workspaceId, conversationId, { keep }, init(signal)),
    );
  }

  async deleteChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'deleteChatConversation',
      204,
      requestChatConversationDelete(workspaceId, conversationId, init(signal)),
    );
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
    return expectStatus('generateImages', 200, requestImageGeneration(request, init(signal)));
  }

  async imageGenerationProgress(
    requestId: string,
    signal?: AbortSignal,
  ): Promise<ImageGenerationProgress | undefined> {
    const response = await requestImageProgress({ request_id: requestId }, init(signal));
    // Nothing has been reported yet: the endpoint answered 204 and says no more than that.
    if (response.status === 204) return undefined;
    return response.data;
  }

  async listImagePrompts(signal?: AbortSignal): Promise<ImagePrompt[]> {
    return expectStatus('listImagePrompts', 200, requestImagePrompts(init(signal)));
  }

  async saveImagePrompt(prompt: ImagePrompt, signal?: AbortSignal): Promise<ImagePrompt> {
    return expectStatus('saveImagePrompt', 200, requestImagePromptSave(prompt, init(signal)));
  }

  async deleteImagePrompt(promptId: string, signal?: AbortSignal): Promise<void> {
    await requestImagePromptDelete(promptId, init(signal));
  }

  async getToolbarLayout(signal?: AbortSignal): Promise<ToolbarLayout | undefined> {
    const data = await expectStatus('getToolbarLayout', 200, requestToolbarLayout(init(signal)));
    return data === null ? undefined : toolbarLayoutFromDto(data);
  }

  async saveToolbarLayout(layout: ToolbarLayout, signal?: AbortSignal): Promise<ToolbarLayout> {
    const data = await expectStatus(
      'saveToolbarLayout',
      200,
      requestToolbarLayoutSave(toolbarLayoutToDto(layout), init(signal)),
    );
    return toolbarLayoutFromDto(data);
  }

  async resetToolbarLayout(signal?: AbortSignal): Promise<void> {
    await requestToolbarLayoutReset(init(signal));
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
      init(signal),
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
    return expectStatus('saveGeneratedImage', 200, requestImageSave(request, init(signal)));
  }

  async discardImageBatch(generationId: string, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'discardImageBatch',
      204,
      requestImageBatchDiscard({ generationId }, init(signal)),
    );
  }

  async listLlmProfiles(signal?: AbortSignal): Promise<LlmProfile[]> {
    return expectStatus('listLlmProfiles', 200, requestLlmProfiles(init(signal)));
  }

  async createLlmProfile(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return expectStatus('createLlmProfile', 201, requestLlmProfileCreation(request, init(signal)));
  }

  async updateLlmProfile(
    profileId: string,
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return expectStatus(
      'updateLlmProfile',
      200,
      requestLlmProfileUpdate(profileId, request, init(signal)),
    );
  }

  async deleteLlmProfile(
    profileId: string,
    request: DeleteLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'deleteLlmProfile',
      204,
      requestLlmProfileDeletion(profileId, request, init(signal)),
    );
  }

  async cloneLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    return expectStatus('cloneLlmProfile', 201, requestLlmProfileClone(profileId, init(signal)));
  }

  async exportLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileExport> {
    return expectStatus('exportLlmProfile', 200, requestLlmProfileExport(profileId, init(signal)));
  }

  async classifyLlmEndpoint(baseUrl: string, signal?: AbortSignal): Promise<LlmEndpointLocality> {
    return expectStatus(
      'classifyLlmEndpoint',
      200,
      requestLlmEndpointClassification({ baseUrl }, init(signal)),
    );
  }

  async listLlmRoles(signal?: AbortSignal): Promise<LlmRoles> {
    return expectStatus('listLlmRoles', 200, requestLlmRoles(init(signal)));
  }

  async setLlmRole(
    role: LlmRole,
    request: SaveLlmRoleRequest,
    signal?: AbortSignal,
  ): Promise<LlmRoles> {
    return expectStatus('setLlmRole', 200, requestLlmRoleSet(role, request, init(signal)));
  }

  async clearLlmRole(role: LlmRole, signal?: AbortSignal): Promise<LlmRoles> {
    return expectStatus('clearLlmRole', 200, requestLlmRoleClear(role, init(signal)));
  }

  async grantLlmProfileConsent(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    return expectStatus(
      'grantLlmProfileConsent',
      200,
      requestLlmProfileConsent(profileId, init(signal)),
    );
  }

  async activateLlmProfile(
    profileId: string,
    consent: boolean,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return expectStatus(
      'activateLlmProfile',
      200,
      requestLlmProfileActivation(profileId, { consent }, init(signal)),
    );
  }

  async testLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileTestResult> {
    return expectStatus('testLlmProfile', 200, requestLlmProfileTest(profileId, init(signal)));
  }

  async discoverLlmProfileModels(profileId: string, signal?: AbortSignal): Promise<string[]> {
    return expectStatus(
      'discoverLlmProfileModels',
      200,
      requestLlmProfileModelDiscovery(profileId, init(signal)),
    );
  }

  async discoverLlmProfileDraftModels(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<string[]> {
    return expectStatus(
      'discoverLlmProfileDraftModels',
      200,
      requestLlmProfileDraftModelDiscovery(request, init(signal)),
    );
  }

  async discoverLlmProfileDraftModelLimits(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmModelLimits> {
    return expectStatus(
      'discoverLlmProfileDraftModelLimits',
      200,
      requestLlmProfileDraftModelLimits(request, init(signal)),
    );
  }

  async previewDocumentSummary(
    request: PreviewDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummaryPreview> {
    return expectStatus(
      'previewDocumentSummary',
      200,
      requestDocumentSummaryPreview(request, init(signal)),
    );
  }

  async generateDocumentSummary(
    request: GenerateDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary> {
    return expectStatus(
      'generateDocumentSummary',
      200,
      requestDocumentSummaryGeneration(request, init(signal)),
    );
  }

  async getDocumentSummary(
    request: GetDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary | null> {
    return expectStatus(
      'getDocumentSummary',
      200,
      requestDocumentSummaryGet(request, init(signal)),
    );
  }

  async getCorpusThemeStatus(
    request: GetCorpusThemeStatusRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeStatus> {
    return expectStatus(
      'getCorpusThemeStatus',
      200,
      requestCorpusThemeStatus(request, init(signal)),
    );
  }

  async analyzeCorpusThemes(
    request: AnalyzeCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemesResponse> {
    return expectStatus(
      'analyzeCorpusThemes',
      200,
      requestCorpusThemesAnalysis(request, init(signal)),
    );
  }

  async analyzeVocabularyThemes(
    request: AnalyzeVocabularyThemesRequest,
    signal?: AbortSignal,
  ): Promise<VocabularyThemesResponse> {
    return expectStatus(
      'analyzeVocabularyThemes',
      200,
      requestVocabularyThemesAnalysis(request, init(signal)),
    );
  }

  async sampleConceptHits(
    request: SampleConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<ConceptReviewSample> {
    return expectStatus('sampleConceptHits', 200, requestSampleConceptHits(request, init(signal)));
  }

  async verifyConceptHits(
    request: VerifyConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<VerifyConceptHitsResponse> {
    return expectStatus('verifyConceptHits', 200, requestVerifyConceptHits(request, init(signal)));
  }

  async getThemeGaps(request: ThemeGapsRequest, signal?: AbortSignal): Promise<ThemeGaps> {
    return expectStatus('getThemeGaps', 200, requestThemeGaps(request, init(signal)));
  }

  async proposeThemeConcept(
    request: ProposeThemeConceptRequest,
    signal?: AbortSignal,
  ): Promise<ProposedConcept> {
    return expectStatus('proposeThemeConcept', 200, requestThemeConcept(request, init(signal)));
  }

  async listCases(request: ListCasesRequest, signal?: AbortSignal): Promise<readonly Case[]> {
    return expectStatus('listCases', 200, requestListCases(request, init(signal)));
  }

  async updateCase(request: UpdateCaseRequest, signal?: AbortSignal): Promise<Case> {
    return expectStatus('updateCase', 200, requestUpdateCase(request, init(signal)));
  }

  async exportCase(request: ExportCaseRequest, signal?: AbortSignal): Promise<ExportedCase> {
    return expectStatus('exportCase', 200, requestExportCase(request, init(signal)));
  }

  async verifyCaseManifest(
    request: VerifyManifestRequest,
    signal?: AbortSignal,
  ): Promise<ManifestCheck> {
    return expectStatus('verifyCaseManifest', 200, requestVerifyCase(request, init(signal)));
  }

  async analyzeConceptCounts(
    request: ConceptAnalysisRequest,
    signal?: AbortSignal,
  ): Promise<ConceptAnalysis> {
    return expectStatus('analyzeConceptCounts', 200, requestConceptCounts(request, init(signal)));
  }

  async listConceptRecords(
    request: ConceptRecordsRequest,
    signal?: AbortSignal,
  ): Promise<ConceptRecords> {
    return expectStatus('listConceptRecords', 200, requestConceptRecords(request, init(signal)));
  }

  async findBestSentence(
    request: BestSentenceRequest,
    signal?: AbortSignal,
  ): Promise<BestSentence> {
    return expectStatus('findBestSentence', 200, requestBestSentence(request, init(signal)));
  }

  async getLabellingJobs(signal?: AbortSignal): Promise<LabellingJobs> {
    return expectStatus('getLabellingJobs', 200, requestLabellingJobs(init(signal)));
  }

  async cancelLabellingJob(
    request: CancelLabellingJobRequest,
    signal?: AbortSignal,
  ): Promise<LabellingJobs> {
    return expectStatus(
      'cancelLabellingJob',
      200,
      requestCancelLabellingJob(request, init(signal)),
    );
  }

  async getStanceJobStatus(
    request: StanceJobRequest,
    signal?: AbortSignal,
  ): Promise<StanceJobStatus> {
    return expectStatus('getStanceJobStatus', 200, requestStanceJobStatus(request, init(signal)));
  }

  async cancelStanceJob(request: StanceJobRequest, signal?: AbortSignal): Promise<StanceJobStatus> {
    return expectStatus('cancelStanceJob', 200, requestCancelStanceJob(request, init(signal)));
  }

  async overruleStance(request: OverruleStanceRequest, signal?: AbortSignal): Promise<Stance> {
    return expectStatus('overruleStance', 200, requestOverruleStance(request, init(signal)));
  }

  async recordAnalystDecision(
    request: RecordAnalystDecisionRequest,
    signal?: AbortSignal,
  ): Promise<AnalystDecisionAck> {
    return expectStatus(
      'recordAnalystDecision',
      200,
      requestAnalystDecision(request, init(signal)),
    );
  }

  async applyAnalystExamples(
    request: ApplyAnalystExamplesRequest,
    signal?: AbortSignal,
  ): Promise<ApplyAnalystExamplesResponse> {
    return expectStatus(
      'applyAnalystExamples',
      200,
      requestApplyAnalystExamples(request, init(signal)),
    );
  }

  async exportCorpusThemes(
    request: ExportCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<ExportCorpusThemesResponse> {
    return expectStatus(
      'exportCorpusThemes',
      200,
      requestCorpusThemesExport(request, init(signal)),
    );
  }

  async getCorpusThemeSources(
    request: GetCorpusThemeSourcesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeSources> {
    return expectStatus(
      'getCorpusThemeSources',
      200,
      requestCorpusThemeSources(request, init(signal)),
    );
  }

  async previewRag(request: PreviewRagRequest, signal?: AbortSignal): Promise<RagPreview> {
    return expectStatus('previewRag', 200, requestRagPreview(request, init(signal)));
  }

  async generateRagAnswer(
    request: GenerateRagAnswerRequest,
    signal?: AbortSignal,
  ): Promise<GenerateRagAnswerResponse> {
    return expectStatus('generateRagAnswer', 200, requestRagGeneration(request, init(signal)));
  }

  async saveRagConversation(
    request: SaveRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation> {
    return expectStatus(
      'saveRagConversation',
      200,
      requestRagConversationSave(request, init(signal)),
    );
  }

  async listSavedRagConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation[]> {
    return expectStatus(
      'listSavedRagConversations',
      200,
      requestRagConversationList({ workspaceId }, init(signal)),
    );
  }

  async deleteRagConversation(
    request: DeleteRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'deleteRagConversation',
      204,
      requestRagConversationDeletion(request, init(signal)),
    );
  }

  async resolveRagCitation(
    request: ResolveRagCitationRequest,
    signal?: AbortSignal,
  ): Promise<ResolvedRagCitation> {
    return expectStatus(
      'resolveRagCitation',
      200,
      requestRagCitationResolution(request, init(signal)),
    );
  }

  async getKnowledgeCapabilities(signal?: AbortSignal): Promise<KnowledgeCapabilities> {
    return expectStatus(
      'getKnowledgeCapabilities',
      200,
      requestKnowledgeCapabilities(init(signal)),
    );
  }

  async listKnowledgeRoots(
    request: ListKnowledgeRootsRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeRoot[]> {
    return expectStatus('listKnowledgeRoots', 200, requestKnowledgeRoots(request, init(signal)));
  }

  async parseKnowledgeQuery(
    request: ParseKnowledgeQueryRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeQueryInterpretation> {
    return expectStatus(
      'parseKnowledgeQuery',
      200,
      requestKnowledgeQueryParse(request, init(signal)),
    );
  }

  async planKnowledgeSearch(
    request: PlanKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchPlan> {
    return expectStatus(
      'planKnowledgeSearch',
      200,
      requestKnowledgeSearchPlan(request, init(signal)),
    );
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
      const response = await requestKnowledgeSearchExecution(request, init(signal));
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
    await expectStatus(
      'cancelKnowledgeSearch',
      204,
      requestKnowledgeSearchCancellation(request, init(signal)),
    );
  }

  async resolveKnowledgeSource(
    request: ResolveKnowledgeSourceRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSourceLocation> {
    return expectStatus(
      'resolveKnowledgeSource',
      200,
      requestKnowledgeSourceResolution(request, init(signal)),
    );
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
      const response = await requestKnowledgeAnswerGeneration(request, init(signal));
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
    await expectStatus(
      'cancelKnowledgeAnswer',
      204,
      requestKnowledgeAnswerCancellation(request, init(signal)),
    );
  }

  async listConnections(signal?: AbortSignal): Promise<Connection[]> {
    return expectStatus('listConnections', 200, requestConnections(init(signal)));
  }

  async createConnection(
    request: CreateConnectionRequest,
    signal?: AbortSignal,
  ): Promise<Connection> {
    return expectStatus('createConnection', 201, requestConnectionCreation(request, init(signal)));
  }

  async getConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return expectStatus('getConnection', 200, requestConnection(connectionId, init(signal)));
  }

  async updateConnection(
    connectionId: ConnectionId,
    request: UpdateConnectionRequest,
    signal?: AbortSignal,
  ): Promise<Connection> {
    return expectStatus(
      'updateConnection',
      200,
      requestConnectionUpdate(connectionId, request, init(signal)),
    );
  }

  async deleteConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<void> {
    await expectStatus(
      'deleteConnection',
      204,
      requestConnectionDeletion(connectionId, init(signal)),
    );
  }

  async connectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return expectStatus(
      'connectConnection',
      200,
      requestConnectionConnect(connectionId, init(signal)),
    );
  }

  async disconnectConnection(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<Connection> {
    return expectStatus(
      'disconnectConnection',
      200,
      requestConnectionDisconnect(connectionId, init(signal)),
    );
  }

  async testConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return expectStatus('testConnection', 200, requestConnectionTest(connectionId, init(signal)));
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
      const data = await expectStatus(
        'beginOneDriveAuthorization',
        201,
        requestOneDriveAuthorizationBegin(connectionId, init(signal)),
      );
      authorizationWindow.location.href = trustedOneDriveAuthorizationUrl(data.authorizationUrl);
      return data;
    } catch (error) {
      authorizationWindow.close();
      throw error;
    }
  }

  async listOneDriveDrives(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<OneDriveDriveOptions> {
    return expectStatus(
      'listOneDriveDrives',
      200,
      requestOneDriveDrives(connectionId, init(signal)),
    );
  }

  async getOneDriveAuthorizationAttempt(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return expectStatus(
      'getOneDriveAuthorizationAttempt',
      200,
      requestOneDriveAuthorizationAttempt(attemptId, init(signal)),
    );
  }

  async cancelOneDriveAuthorization(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return expectStatus(
      'cancelOneDriveAuthorization',
      200,
      requestOneDriveAuthorizationCancel(attemptId, init(signal)),
    );
  }

  async probeSshHostKey(connectionId: ConnectionId, signal?: AbortSignal): Promise<HostKeyProbe> {
    return expectStatus('probeSshHostKey', 200, requestSshHostKeyProbe(connectionId, init(signal)));
  }

  async acceptSshHostKey(
    connectionId: ConnectionId,
    fingerprint: string,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'acceptSshHostKey',
      204,
      requestSshHostKeyAcceptance(connectionId, { fingerprint }, init(signal)),
    );
  }

  async previewSshConfigImport(signal?: AbortSignal): Promise<SshConfigPreview> {
    return expectStatus('previewSshConfigImport', 200, requestSshConfigPreview(init(signal)));
  }

  async importSshConfig(
    aliases: readonly string[],
    signal?: AbortSignal,
  ): Promise<SshConfigImportResult> {
    return expectStatus(
      'importSshConfig',
      200,
      requestSshConfigImport({ aliases: [...aliases] }, init(signal)),
    );
  }

  async answerSshPrompt(
    promptId: string,
    answers: readonly string[] | null,
    signal?: AbortSignal,
  ): Promise<void> {
    await expectStatus(
      'answerSshPrompt',
      204,
      requestSshPromptAnswer(
        promptId,
        { answers: answers === null ? null : [...answers] },
        init(signal),
      ),
    );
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

delegateMethods(HttpFileManagerClient, { documentPreviewClient: HttpDocumentPreviewClient });
