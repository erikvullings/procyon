//! Wire types for both hosts (task 0007).
//!
//! DTOs are converted explicitly to and from `fm-domain` types; they are never
//! reused as internal domain models (specification §3 rule 5). Keeping them in
//! one crate is what lets the Tauri commands and the REST endpoints stay
//! byte-for-byte compatible.

pub mod action;
pub mod agent_checkpoint;
pub mod agent_friction;
pub mod agent_lessons;
pub mod application_uninstall;
pub mod attributes;
mod audio_tags;
mod automation_rule;
mod calculator;
pub mod cases;
pub mod chat;
pub mod checksum;
mod comic_compression;
pub mod command_assessment;
pub mod comparison;
mod concept_analysis;
mod concept_records;
pub mod connection;
pub mod corpus_themes;
pub mod diagnostics;
pub mod disk_usage;
mod document_preview;
pub mod document_summary;
mod encrypted_folder;
pub mod entry;
pub mod error;
pub mod faces;
pub mod facet_filter;
pub mod file_approval;
pub mod file_assistant;
pub mod file_diff;
pub mod file_tags;
pub mod files;
pub mod finder_tags;
pub mod geo;
pub mod git;
pub mod health;
pub mod image_generation;
mod image_metadata;
pub mod image_prompts;
pub mod image_transform;
pub mod knowledge;
mod labelling;
pub mod lan;
pub mod link_doctor;
pub mod llm_profile;
pub mod location;
pub mod mcp;
pub mod metadata_tokens;
pub mod music_duplicates;
mod name_index;
pub mod network;
pub mod notes;
pub mod operation;
mod pdf_edit;
pub mod photo_culling;
pub mod photo_write_back;
pub mod photos;
pub mod plugin;
pub mod rag;
mod recipe;
pub mod redaction;
pub mod requests;
pub mod runtime;
pub mod search;
pub mod semantic_components;
pub mod semantic_library;
pub mod semantic_ocr;
pub mod semantic_vocabulary;
pub mod settings;
mod settings_bundle;
pub mod snapshot;
pub mod snapshots;
pub mod split;
pub mod sqlite;
mod stance;
pub mod system_location;
pub mod terminal_assist;
mod theme_gaps;
pub mod toolbar_layout;
pub mod transfer_recovery;
pub mod vault;
mod video;
pub mod watched_folders;
pub mod workspace;
pub mod workspace_command;

pub use action::{
    ActionContextRequirementsDto, ActionDescriptorDto, ActionInvocationContextDto, ActionResultDto,
    ActionSourceDto, InvokeActionRequestDto, KeyChordDto,
};
pub use agent_checkpoint::{
    AgentCheckpointDto, AgentRewindProblemDto, AgentRewindReportDto, RewindAgentFilesRequestDto,
};
pub use agent_friction::{
    AgentFrictionCategoryDto, AgentFrictionProbeDto, AgentFrictionProbeKindDto,
    AgentFrictionProfileDto, AgentFrictionReportDto, AgentToolFrictionDto, AgentTurnEndCountDto,
};
pub use agent_lessons::{
    AgentLessonDto, AgentLessonSourceDto, AgentLessonStatusDto, AgentLessonsDto,
    RememberAgentLessonRequestDto, SetAgentLessonStatusRequestDto,
};
pub use application_uninstall::{
    ApplicationUninstallCandidateDto, DiscoverApplicationUninstallCandidatesRequestDto,
    DiscoverApplicationUninstallCandidatesResponseDto, RemoveApplicationDockIconRequestDto,
    RemoveApplicationDockIconResponseDto,
};
pub use attributes::{
    AttributeChangeDto, AttributeEntryDto, AttributeScopeDto, AttributeSnapshotDto,
    AttributeSupportDto, AttributeUnsupportedReasonDto, ChangeAttributesDto,
    InspectAttributesRequestDto, InspectAttributesResponseDto, PreviewAttributeChangeRequestDto,
    PreviewAttributeChangeResponseDto,
};
pub use audio_tags::{
    AudioTagChangesDto, AudioTagEditDto, AudioTagsDto, ExtractAudioCoverRequestDto,
    ReadAudioTagsRequestDto,
};
pub use automation_rule::{
    AutomationRuleDocumentDto, AutomationRuleDto, ImportRulesRequestDto, RuleActivityDto,
    RuleConditionDto, RuleConditionsDto, RuleDateFieldDto, RuleDryRunDto, RuleGroupDto,
    RuleMatchDto, RuleScheduleDto, RuleTriggerDto,
};
pub use calculator::{CalculateRequestDto, CalculateResponseDto};
pub use cases::*;
pub use chat::{
    CancelChatReplyRequestDto, ChatConversationDto, ChatConversationSummaryDto, ChatFailureDto,
    ChatImageDto, ChatMessageDto, ChatReplyEventDto, ChatReplyRequestDto, ChatRoleDto,
    ChatSkillDto, ForkChatConversationRequestDto, RenameChatConversationRequestDto,
    RewindChatConversationRequestDto,
};
pub use checksum::{
    ChecksumAlgorithmDto, ChecksumEntryDto, ChecksumFileDto, ChecksumPageDto, DuplicateFileDto,
    DuplicateGroupDto, DuplicatePageDto, DuplicateProgressDto, DuplicateScanStageDto,
    DuplicateStatsDto, HardlinkClusterDto, RenderChecksumFileRequestDto,
    SaveChecksumFileRequestDto, SaveChecksumFileResponseDto, StartChecksumRequestDto,
    StartChecksumResponseDto, StartDuplicateScanRequestDto, StartDuplicateScanResponseDto,
    VerificationReportDto, VerificationResultDto, VerificationStatusDto,
    VerifyChecksumFileRequestDto,
};
pub use comic_compression::{
    ComicCompressionDto, ComicCopyNamingDto, ComicFormatDto, ComicLandscapeDto, ComicOutputDto,
    ComicResizeModeDto,
};
pub use command_assessment::{
    CommandAssessmentDto, CommandDangerKindDto, CommandEffectsDto, ScriptEffectsDto,
    ScriptLanguageDto,
};
pub use comparison::{
    ApplySyncPlanRequestDto, ApplySyncPlanResponseDto, ComparisonCriteriaDto, ComparisonEntryDto,
    ComparisonEntrySideDto, ComparisonPageDto, ComparisonStatusDto, GenerateSyncPlanRequestDto,
    StartComparisonRequestDto, StartComparisonResponseDto, SyncActionDto, SyncModeDto, SyncPlanDto,
    SyncPlanItemDto,
};
pub use concept_analysis::*;
pub use concept_records::*;
pub use connection::{
    AcceptSshHostKeyRequestDto, AnswerSshPromptRequestDto, BeginOneDriveAuthorizationResponseDto,
    ConnectionConfigurationDto, ConnectionDto, ConnectionKindDto, ConnectionSecretInputDto,
    ConnectionStatusDto, CreateConnectionRequestDto, FtpConnectionConfigurationDto, HostKeyHopDto,
    HostKeyPolicyDto, HostKeyProbeDto, ImportSshConfigRequestDto, OneDriveAuthorizationAttemptDto,
    OneDriveAuthorizationErrorCodeDto, OneDriveAuthorizationStatusDto,
    OneDriveConnectionConfigurationDto, OneDriveDriveOptionDto, OneDriveDriveOptionKindDto,
    OneDriveDriveOptionsDto, OneDriveDriveSelectionDto, OneDriveDriveTypeDto,
    S3ConnectionConfigurationDto, SmbConnectionConfigurationDto, SshAuthenticationMethodDto,
    SshConfigHostDto, SshConfigImportResultDto, SshConfigPreviewDto, SshConnectionConfigurationDto,
    UpdateConnectionRequestDto, WebDavAuthenticationSchemeDto, WebDavConnectionConfigurationDto,
};
pub use corpus_themes::{
    AnalystDecisionAckDto, AnalystDecisionDto, AnalystDecisionKindDto,
    AnalyzeCorpusThemesRequestDto, AnalyzeVocabularyThemesRequestDto,
    ApplyAnalystExamplesRequestDto, ApplyAnalystExamplesResponseDto, ConceptPrecisionEstimateDto,
    ConceptReviewSampleDto, CorpusThemeDto, CorpusThemeExportFormatDto, CorpusThemeOutcomeDto,
    CorpusThemeSourcesDto, CorpusThemeStatusDto, CorpusThemesDto, CorpusThemesResponseDto,
    DocumentThemeMixtureDto, ExportCorpusThemesRequestDto, ExportCorpusThemesResponseDto,
    GetCorpusThemeSourcesRequestDto, GetCorpusThemeStatusRequestDto, NoThemeDto,
    RecordAnalystDecisionRequestDto, SampleConceptHitsRequestDto, ThemeConceptDto,
    ThemeExportLabelDto, ThemeKeywordDto, ThemeMapPointDto, ThemePassageDto, ThemeShareDto,
    VocabularyConceptPassageDto, VocabularyConceptThemeDto, VocabularyMapPointDto,
    VocabularyThemesDto, VocabularyThemesResponseDto,
};
pub use diagnostics::{
    ConnectionStateDto, DiagnosticErrorDto, DiagnosticsDto, OperationQueueStatusDto,
    PluginStatusDto,
};
pub use disk_usage::{
    CompareDiskUsageScanRequestDto, CompareDiskUsageScanResponseDto, DISK_USAGE_FLAG_COLLAPSED,
    DISK_USAGE_FLAG_KIND_MASK, DeleteSavedDiskUsageScanRequestDto, DiskUsageChangeDto,
    DiskUsageCleanupCandidateDto, DiskUsageCleanupKindDto, DiskUsageNodeDto, DiskUsageNodeKindDto,
    DiskUsageTreeDto, DiskUsageUnreadableEntryDto, DiskUsageUnreadableReasonDto,
    ListSavedDiskUsageScansRequestDto, ListSavedDiskUsageScansResponseDto,
    SaveDiskUsageScanRequestDto, SavedDiskUsageScanDto, ScanDiskUsageRequestDto,
    ScanDiskUsageResponseDto, join_disk_usage_uri,
};
pub use document_preview::{
    CertificateDto, CertificateFileDto, CertificatePasswordDto, ExecutableArchitectureDto,
    ExecutableFactDto, ExecutableFieldDto, ExecutableInfoDto, ExecutableKindDto,
    ExecutableSectionDto, FontInfoDto, MailAttachmentDto, MailInlineImageDto, MailPreviewDto,
    ReadCertificatesRequestDto, ReadExecutableRequestDto, ReadFontInfoRequestDto,
    ReadMailRequestDto,
};
pub use document_summary::{
    DocumentSummaryDto, DocumentSummaryPreviewDto, DocumentSummarySelectionModeDto,
    DocumentSummaryTargetDto, GenerateDocumentSummaryRequestDto, GetDocumentSummaryRequestDto,
    PreviewDocumentSummaryRequestDto, SummaryKeyPassageDto, SummaryProfileDisclosureDto,
};
pub use encrypted_folder::{
    EncryptedFolderCreatedDto, EncryptedFolderDto, EncryptedFolderInspectRequestDto,
    EncryptedFolderInspectionDto, EncryptedFolderLockRequestDto, EncryptedFolderOpenRequestDto,
    EncryptedFolderPassphraseRequestDto, EncryptedFolderSettingsDto, EncryptedFoldersDto,
};
pub use entry::{
    ArchiveInfoDto, CloudProviderDto, EntryKindDto, EntryLocationRequestDto, EntryMetadataDto,
    EntrySummaryDto, HydrationOutcomeDto, ImageDimensionsDto, MediaMetadataDto, OwnershipInfoDto,
    PermissionsInfoDto,
};
pub use error::{ApplicationErrorCode, ApplicationErrorDto};
pub use faces::{
    EnableFacesRequestDto, FaceClusterDto, FaceClusterPageDto, FaceDetailDto,
    FaceLicenceAcceptanceDto, FaceModelFileDto, FaceModelLicenceDto, FacePackDto, FacePackInfoDto,
    FacesComponentStatusDto, ListFaceClustersRequestDto, MergeFaceClustersRequestDto,
    NameFaceClusterRequestDto, RejectFacesRequestDto, RejectFacesResponseDto,
    RemoveFacesResponseDto, SplitFaceClusterRequestDto, SplitFaceClusterResponseDto,
};
pub use facet_filter::{
    FacetFilterDto, FacetFilterOpDto, FacetFilterValueDto, FacetIncludeExcludeDto, FacetRangeDto,
    FacetScalarDto,
};
pub use file_approval::{
    FileApprovalAnswerDto, FileApprovalDecisionDto, FileApprovalDto, FileApprovalKindDto,
    RuleProposalDto,
};
pub use file_assistant::{
    CancelFileAssistantRequestDto, FileAssistantEventDto, FileAssistantFailureDto,
    FileAssistantMessageDto, FileAssistantRequestDto, FileAssistantRoleDto,
};
pub use file_diff::{
    CloseDiffRequestDto, DiffFilesRequestDto, DiffFilesResponseDto, DiffRowDto, DiffRowKindDto,
    DiffRowsRequestDto, DiffRowsResponseDto, DiffSegmentDto, FileDiffOutcomeDto,
};
pub use file_tags::{
    AssignFileTagRequestDto, CreateFileTagRequestDto, DeleteFileTagRequestDto, FileTagDto,
    FileTagsDto, GetFileTagsRequestDto, GetFileTagsResponseDto, ListFileTagsResponseDto,
    TagColorDto, TagSummaryDto, UpdateFileTagRequestDto,
};
pub use files::{
    ArchiveCredentialRequestDto, ArchiveEditDto, ArchiveSummaryRequestDto,
    ArchiveSummaryResponseDto, CalculateFolderSizeRequestDto, CalculateFolderSizeResponseDto,
    CreateFaviconRequestDto, CreateFaviconResponseDto, CreateFileWithContentRequestDto,
    CreateShareLinkRequestDto, DocxPreviewResourceDto, DocxPreviewSessionRequestDto,
    EditorConfigDto, FaviconConflictDto, GetFileGitHistoryRequestDto, GetFileGitHistoryResponseDto,
    GetGitRepositoryRequestDto, GetGitRepositoryResponseDto, GitLogEntryDto, GitRepositoryDto,
    IndentStyleDto, JsonTokenKindDto, JsonTokenSpanDto, LoadEditableFileRequestDto,
    LoadEditableFileResponseDto, OpenDocxPreviewRequestDto, OpenDocxPreviewResponseDto,
    OpenPptxPreviewRequestDto, OpenPptxPreviewResponseDto, OpenStructuredViewRequestDto,
    OpenStructuredViewResponseDto, PptxPreviewSessionRequestDto, PreviousVersionDto,
    PreviousVersionSourceDto, PreviousVersionTargetDto, PreviousVersionsRequestDto,
    PreviousVersionsResponseDto, ReadDocxPreviewResourceRequestDto,
    ReadDocxPreviewResourceResponseDto, ReadFileRangeRequestDto, ReadFileRangeResponseDto,
    ReadPptxPreviewPdfRequestDto, ReadStructuredJsonWindowRequestDto,
    ReadStructuredJsonWindowResponseDto, ReadStructuredRowsRequestDto,
    ReadStructuredRowsResponseDto, RememberedArchivePasswordDto,
    RememberedArchivePasswordRequestDto, RenameItemDto, RenameProblemDto, RenameProblemKindDto,
    ResolveArchiveEditRequestDto, SaveEditableFileRequestDto, SaveEditableFileResponseDto,
    SavedVersionCopyDto, SearchInFileMatchDto, SearchInFileRequestDto, SearchInFileResponseDto,
    SearchStructuredRowsRequestDto, SearchStructuredRowsResponseDto, ShareLinkDto,
    ShareLinkKindDto, ShareLinkScopeDto, StructuredCellDto, StructuredCellValueTypeDto,
    StructuredHeaderModeDto, StructuredRowDto, StructuredSheetDto, StructuredViewFormatDto,
    StructuredViewKindDto, StructuredViewSessionRequestDto, StructuredViewStatusDto,
    SwitchGitBranchRequestDto, SwitchGitBranchResponseDto, TextLineEndingDto,
    UpdateStructuredViewRequestDto, ValidateRenameBatchRequestDto, ValidateRenameBatchResponseDto,
};
pub use finder_tags::{FinderTagColorDto, FinderTagDto, FinderTagsDto, SpotlightCommentDto};
pub use geo::{
    ConvertGeoTextRequestDto, ConvertGeoTextResponseDto, CsvGeoInfoDto, CsvGeoOptionsDto,
    GeoConversionReportDto, GeoDocumentDto, GeoErrorDto, GeoIssueDto, GeoLayerDto, GeoMessageDto,
    GeoMinifyDto, GeoOverlayDto, GeoProfilePointDto, GeoTrackDto, GeoTransformDto, GeocodePlaceDto,
    GeocodeRequestDto, GeocodeResponseDto, ParseGeoTextRequestDto, PreviewGeoConversionRequestDto,
    PreviewGeoConversionResponseDto, PreviewGeoMinifyRequestDto, PreviewGeoMinifyResponseDto,
    ReadGeoFileRequestDto,
};
pub use git::{
    GitCommitDto, GitCommitRefDto, GitDiffSideDto, GitDiscardRequestDto, GitFileDiffRequestDto,
    GitFileDiffResponseDto, GitStageRequestDto, GitStagedFileDto, GitStagedKindDto,
    GitStagedRequestDto, GitStagedResponseDto,
};
pub use health::{HealthDto, HealthStatusDto};
pub use image_generation::{
    CancelImageGenerationRequestDto, DiscardImageBatchRequestDto, GenerateImagesRequestDto,
    GeneratedImageBytesDto, GeneratedImageDto, ImageBatchDto, ImageGenerationProgressDto,
    ImageQualityDto, ImageSourceDto, SaveGeneratedImageRequestDto, SaveGeneratedImageResponseDto,
};
pub use image_metadata::{
    CaptureTimeDto, GpsPositionDto, ImageGpsEntryDto, ImageMetadataDto, ImageMetadataEditDto,
    ImageSummaryEntryDto, ImageTagDto, ImageTagGroupDto, ReadImageGpsRequestDto,
    ReadImageGpsResponseDto, ReadImageMetadataRequestDto, ReadImageSummariesRequestDto,
    ReadImageSummariesResponseDto,
};
pub use image_prompts::ImagePromptDto;
pub use image_transform::{
    ImageColorDto, ImageFormatDto, ImageKeptFieldDto, ImageMetadataPolicyDto, ImageResizeDto,
    ImageResizeModeDto, ImageTransformDto, ImageTurnDto, ImageUnalignedDto,
};
pub use knowledge::{
    CancelKnowledgeAnswerRequestDto, CancelKnowledgeSearchRequestDto,
    ExecuteKnowledgeSearchRequestDto, GenerateKnowledgeAnswerRequestDto, KnowledgeActionDto,
    KnowledgeAnswerCitationDto, KnowledgeAnswerDepthDto, KnowledgeAnswerDto,
    KnowledgeCapabilitiesDto, KnowledgeCoverageDto, KnowledgeDiagnosticCodeDto,
    KnowledgeDiagnosticDto, KnowledgeDiagnosticSeverityDto, KnowledgeEvidenceDto,
    KnowledgeExcludedFieldDto, KnowledgeNeedDto, KnowledgeOutputFormatDto,
    KnowledgeParseAmbiguityDto, KnowledgeParseConfidenceDto, KnowledgePlannedSearchDto,
    KnowledgeQueryDraftDto, KnowledgeQueryIntentDto, KnowledgeQueryInterpretationDto,
    KnowledgeRankContributionDto, KnowledgeRetrievalModeDto, KnowledgeRootDto, KnowledgeRouteDto,
    KnowledgeRouteFallbackReasonDto, KnowledgeRouteOutcomeDto, KnowledgeScopeDto,
    KnowledgeScopeKindDto, KnowledgeScopeSelectorDto, KnowledgeScopeSelectorKindDto,
    KnowledgeSearchOptionsDto, KnowledgeSearchPlanDto, KnowledgeSearchPriorityDto,
    KnowledgeSearchReasonDto, KnowledgeSearchReasonKindDto, KnowledgeSearchResultDto,
    KnowledgeSearchTraceDto, KnowledgeSourceLocationDto, KnowledgeTracedQueryDto,
    ListKnowledgeRootsRequestDto, ParseKnowledgeQueryRequestDto, PlanKnowledgeSearchRequestDto,
    ResolveKnowledgeSourceRequestDto,
};
pub use labelling::*;
pub use lan::{
    AcceptLanOfferRequestDto, ConfigureLanRequestDto, LanConflictPolicyDto, LanDeviceDto,
    LanDeviceRequestDto, LanOfferDto, LanOfferRequestDto, LanPeerDto, LanStatusDto,
    PairLanDeviceRequestDto, SendToLanDeviceRequestDto, UpdateLanPeerRequestDto,
};
pub use link_doctor::{
    FindLinkReplacementsRequestDto, FindLinkReplacementsResponseDto, LinkDoctorPageDto,
    LinkProblemDto, LinkProblemKindDto, LinkReplacementCandidateDto, StartLinkDoctorScanRequestDto,
    StartLinkDoctorScanResponseDto,
};
pub use llm_profile::{
    ActivateLlmProfileRequestDto, ClassifyLlmEndpointRequestDto, DeleteLlmProfileRequestDto,
    DetectedLlmServerDto, LlmAdvancedSettingsDto, LlmApiCapabilityDto, LlmCredentialInputDto,
    LlmDiscoveryChoiceDto, LlmDiscoveryStatusDto, LlmEndpointLocalityDto, LlmModelLimitsDto,
    LlmPresetDto, LlmProfileDto, LlmProfileExportDto, LlmProfilePresetDto, LlmProfileTestResultDto,
    LlmRoleAssignmentDto, LlmRoleDto, LlmRolesDto, LlmTestErrorCategoryDto, LlmTlsPolicyDto,
    LlmWireProtocolDto, OrphanLlmCredentialDispositionDto, SaveLlmProfileRequestDto,
    SaveLlmRoleRequestDto, ThinkingEffortDto, ThinkingOriginDto, ThinkingSupportDto,
    ToolCallingProbeDto,
};
pub use location::LocationDto;
pub use mcp::{McpSecretDto, McpServerStateDto, McpServerStatusDto, StoreMcpSecretRequestDto};
pub use metadata_tokens::{
    MetadataTokenValuesDto, ResolveMetadataTokensRequestDto, ResolveMetadataTokensResponseDto,
};
pub use music_duplicates::{
    MusicDuplicateConfidenceDto, MusicDuplicateFileDto, MusicDuplicateGroupDto,
    MusicDuplicatePageDto, MusicDuplicateScanPhaseDto, StartMusicDuplicateScanRequestDto,
    StartMusicDuplicateScanResponseDto,
};
pub use name_index::{ConfigureNameIndexDto, NameIndexDto, NameIndexFolderDto, NameIndexStateDto};
pub use network::{
    MountNetworkHostRequestDto, NetworkConnectionPrefillDto, NetworkHostDto, NetworkHostsDto,
    NetworkServiceDto, NetworkServiceKindDto,
};
pub use notes::{
    ApplyNoteRenameRequestDto, CaptureNoteRequestDto, DailyNoteRequestDto, DraftNoteRequestDto,
    NoteAttachmentDto, NoteBacklinkDto, NoteBacklinksDto, NoteBacklinksRequestDto, NoteDraftDto,
    NoteDto, NoteHitDto, NoteLineChangeDto, NoteListDto, NoteListEntryDto, NoteProposalDto,
    NoteRenamePreviewDto, NoteRenameRequestDto, NoteRewriteDto, NoteTargetDto,
    NotesCaptureTargetDto, NotesPreferencesDto, NotesSearchResultDto, NotesSearchStrategyDto,
    NotesSetupDto, ReadNoteRequestDto, SaveNoteAttachmentRequestDto, SearchNotesRequestDto,
    SetNotesRootRequestDto,
};
pub use operation::{
    ArchiveCreateOptionsDto, ArchiveFormatDto, ConflictResolutionDto, EntryRefDto, LinkKindDto,
    LinkKindOptionDto, LinkOptionsDto, LinkOptionsRequestDto, LinkRequestDto, LinkRequirementDto,
    LinkTargetStyleDto, OperationCompanionDto, OperationCompanionsRequestDto,
    OperationCompanionsResponseDto, OperationConflictPolicyDto, OperationDto,
    OperationEntryErrorDto, OperationFailureDto, OperationKindDto, OperationPageDto,
    OperationProgressDto, OperationStateDto, OperationUndoDto, OperationVerificationDto,
    ResolveLinkTargetRequestDto, ResolveOperationConflictRequestDto, StartOperationRequestDto,
    SymlinkPolicyDto, TransferConflictsDto, TransferConflictsRequestDto, VerificationMethodDto,
    VerifiedFileDto,
};
pub use pdf_edit::{PdfActionDto, PdfCompressionDto, PdfEditDto, PdfPageDto, PdfPageSizeDto};
pub use photo_culling::{
    PhotoColorLabelDto, PhotoCullingChangeDto, PhotoCullingDto, PhotoFlagDto,
    ReadPhotoCullingRequestDto, ReadPhotoCullingResponseDto,
};
pub use photo_write_back::{
    PhotoSidecarNamingDto, PhotoWriteBackAdditionsDto, PhotoWriteBackFieldDto,
    PhotoWriteBackFieldKindDto, PhotoWriteBackItemDto, PhotoWriteBackOperationDto,
    PhotoWriteBackOptionsDto, PhotoWriteBackPhotoDto, PhotoWriteBackPreviewDto,
    PhotoWriteBackRefusalDto, PhotoWriteBackRegionDto, PhotoWriteBackRequestDto,
    PhotoWriteBackStatusDto, PhotoWriteBackTargetDto, PhotoWriteBackWarningDto,
    StartPhotoWriteBackResponseDto,
};
pub use photos::{
    PhotoBriefDto, PhotoBriefsRequestDto, PhotoBriefsResponseDto, PhotoCaptionResetRequestDto,
    PhotoCaptionResetResponseDto, PhotoClusterDto, PhotoClusterPointDto, PhotoClustersRequestDto,
    PhotoClustersResponseDto, PhotoDescriptionOriginDto, PhotoEstimateBasisDto, PhotoEstimateDto,
    PhotoExclusionResponseDto, PhotoFailureDto, PhotoFailuresPageDto, PhotoFieldSourceDto,
    PhotoGenerationMethodDto, PhotoGpsDto, PhotoJobProgressDto, PhotoJobStatusDto,
    PhotoLocationRequestDto, PhotoOrphansPageDto, PhotoOrphansRequestDto, PhotoRecordDto,
    PhotoRecordResponseDto, PhotoRegionDto, PhotoRegionKindDto, PhotoRootRequestDto,
    PhotoSearchHitDto, PhotoSearchRequestDto, PhotoSearchResponseDto, PhotoSourceDto,
    PhotoSourceEntryDto, PhotoSourceEvidenceDto, PhotoSourceFilterDto, PhotoSourceMarkRequestDto,
    PhotoSourceMarkResponseDto, PhotoSourcePageDto, PhotoSourceQueryRequestDto,
    PhotoSourceSelectionDto, PhotoSourceSelectionRequestDto, PhotoSourcedTextDto,
    PhotoStageRunsDto, PhotoStageTimingDto, PhotoTagOriginDto, PhotoUnavailableReasonDto,
    PhotoUnavailableStageDto, StartPhotoJobResponseDto,
};
pub use plugin::{
    PluginColumnDto, PluginDescriptorDto, PluginIconDefinitionDto, PluginIconThemeDto,
    PluginLogEntryDto, PluginPermissionsDto, PluginPreviewDto, PluginPreviewKindDto,
    PluginPreviewResultDto, PluginSpaPanelDto, RenderPluginPreviewRequestDto,
};
pub use rag::{
    DeleteRagConversationRequestDto, GenerateRagAnswerRequestDto, GenerateRagAnswerResponseDto,
    ListSavedRagConversationsRequestDto, PreviewRagRequestDto, RagAnswerDto, RagAnswerEventDto,
    RagCitationDto, RagCoverageDto, RagEvidenceDto, RagPlanningFallbackReasonDto, RagPreviewDto,
    RagRetrievalStrategyDto, RagScopeDto, RagScopeKindDto, ResolveRagCitationRequestDto,
    ResolvedRagCitationDto, SaveRagConversationRequestDto, SavedRagConversationDto,
    SavedRagTurnDto,
};
pub use recipe::{
    ImportRecipesRequestDto, RecipeBaseDto, RecipeConflictDto, RecipeContextDto, RecipeDocumentDto,
    RecipeDto, RecipeFailurePolicyDto, RecipePlannedItemDto, RecipePlannedStepDto,
    RecipePreviewDto, RecipeProblemDto, RecipeRunDto, RecipeRunStateDto, RecipeStepDto,
    RecipeTargetDto, RunRecipeRequestDto,
};
pub use redaction::{redact, redact_absolute_paths, redact_path};
pub use requests::{
    EntryMetadataRequest, ListDirectoryChildrenRequest, ListDirectoryRequest, NavigateRequest,
    SetDirectoryWatchesRequest, SetPaneActivityRequest,
};
pub use runtime::{CredentialStorageDto, PlatformKindDto, RuntimeCapabilitiesDto, RuntimeKindDto};
pub use search::{
    ConceptHierarchyScopeDto, SearchConceptPredicateDto, SearchContentPredicateDto,
    SearchEntryKindDto, SearchExecutionModeDto, SearchGitStatusDto, SearchModeDto,
    SearchNameModeDto, SearchNamePredicateDto, SearchPredicateKindDto, SearchProviderLimitationDto,
    SearchQueryDto, SearchScopeDto, SearchSemanticConceptSourceDto, SearchSemanticPredicateDto,
    SemanticEvidenceDto, SemanticSearchCoverageDto, SemanticSearchResultDto,
    SemanticSearchScopeDto, StartSearchRequestDto, StartSearchResponseDto,
};
pub use semantic_components::*;
pub use semantic_library::*;
pub use semantic_ocr::*;
pub use semantic_vocabulary::*;
pub use settings::{
    AgentPermissionDto, AgentPermissionModeDto, AgentPermissionRuleDto, AgentPermissionSettingsDto,
    CompareCaseDto, ConflictPolicyDto, DateFormatDto, DefaultPaneLayoutDto,
    DirectoryTreeSettingsDto, DocumentHubSettingsDto, FavouriteLocationDto, FileTemplateDto,
    FileTemplateEntryDto, FileTemplateSourceDto, FilterCriteriaDto, FilterKindDto, FilterPresetDto,
    FilterToggleDto, LanguageDto, LightboxSettingsDto, MapBasemapKindDto, MapGeocoderDto,
    MapSettingsDto, McpSecretSettingDto, McpServerSettingsDto, McpTransportSettingsDto,
    MultiRenameCaseTransformDto, MultiRenamePresetDto, MultiRenameRulesDto, MultiRenameSequenceDto,
    NameSortingDto, PhotoLabelGroupDto, PhotoLabelSettingDto, PhotoTagSettingsDto,
    PictureInfoSettingsDto, QuickFilterMatchModeDto, SavedSearchDto, SettingsDto, SizeFormatDto,
    SyncProfileDto, SyncRunOutcomeDto, SyncRunSummaryDto, SyncRunTriggerDto,
    SyncScheduleConfirmationDto, SyncScheduleDto, TerminalAppDto, TerminalShellIntegrationDto,
    ThemeDto, TreeExpansionDto,
};
pub use settings::{CustomTerminalColoursDto, CustomThemeDto, ImagePresetDto, ThemeSettingsDto};
pub use settings_bundle::{
    ExportSettingsRequestDto, ImportSettingsRequestDto, RestoreSettingsBackupRequestDto,
    SettingsBackupDto, SettingsBundleRequestDto, SettingsImportChoiceDto, SettingsImportModeDto,
    SettingsSectionDto, SettingsSectionPreviewDto,
};
pub use snapshot::{DirectorySnapshotDto, LoadingStateDto, VolumeCapacityDto};
pub use snapshots::{
    SnapshotDiffCountsDto, SnapshotDiffEntryDto, SnapshotDiffKindDto, SnapshotJobKindDto,
    SnapshotJobPageDto, SnapshotJobPhaseDto, StartSnapshotJobRequestDto,
    StartSnapshotJobResponseDto,
};
pub use split::{
    InspectSplitSetRequestDto, InspectSplitSetResponseDto, SplitFileDto, SplitPartDto,
};
pub use sqlite::{
    OpenSqliteViewRequestDto, OpenSqliteViewResponseDto, QuerySqliteViewRequestDto,
    QuerySqliteViewResponseDto, SqliteCellDto, SqliteColumnDto, SqliteColumnFilterDto,
    SqliteFilterOperatorDto, SqliteObjectDto, SqliteObjectKindDto, SqliteQuerySourceDto,
    SqliteSortDto, SqliteValueTypeDto, SqliteViewSessionRequestDto,
};
pub use stance::{
    OverruleStanceRequestDto, StanceDto, StanceJobRequestDto, StanceJobStatusDto, StanceVerdictDto,
    VerifyConceptHitsOutcomeDto, VerifyConceptHitsRequestDto, VerifyConceptHitsResponseDto,
};
pub use system_location::{
    EjectVolumeRequestDto, PurgeTrashResultDto, SystemLocationDto, SystemLocationKindDto,
    TrashItemDto, TrashItemsRequestDto, VolumeDto,
};
pub use terminal_assist::{
    TerminalAssistEventDto, TerminalAssistFilesDto, TerminalAssistKindDto, TerminalAssistReplyDto,
    TerminalAssistRequestDto, TerminalAssistSkillDto, TerminalBlockDto, TerminalCommandDetailsDto,
    TerminalContextDto, TerminalSavedSessionDto, TerminalScriptDto, TerminalToolResultDto,
};
pub use theme_gaps::{
    ProposeThemeConceptRequestDto, ProposedConceptDto, ThemeGapDto, ThemeGapSourceDto,
    ThemeGapsDto, ThemeGapsRequestDto,
};
pub use toolbar_layout::{
    ToolbarLabelModeDto, ToolbarLayoutDto, ToolbarLayoutItemDto, ToolbarSidebarEntryDto,
};
pub use transfer_recovery::{
    InterruptedTransferDto, InterruptedTransfersDto, TransferRecoveryClassDto,
    TransferRecoveryReasonDto,
};
pub use vault::{
    VaultChangePasswordRequestDto, VaultCustomDraftDto, VaultFieldDto, VaultFieldSpecDto,
    VaultFileDto, VaultImportEntryDto, VaultImportFormatDto, VaultImportPreviewDto,
    VaultImportRejectedDto, VaultImportRejectionDto, VaultImportRequestDto, VaultImportResultDto,
    VaultImportStatusDto, VaultItemDto, VaultItemListDto, VaultItemRequestDto, VaultItemSummaryDto,
    VaultItemTypeDto, VaultKeychainRequestDto, VaultOpenRequestDto, VaultPasswordOptionsDto,
    VaultPathRequestDto, VaultRecoveryCodeRequestDto, VaultRevealRequestDto,
    VaultSaveItemRequestDto, VaultSearchRequestDto, VaultSecretDto, VaultSecretTargetDto,
    VaultSettingsRequestDto, VaultStatusDto, VaultTotpCodeDto, VaultTotpDto,
};
pub use video::*;
pub use workspace::{
    ColumnConfigurationDto, CreateWorkspaceRequestDto, DirectoryViewConfigurationDto,
    DirectoryViewModeDto, FolderThumbnailStyleDto, IconSizeDto, NavigationHistoryDto,
    OperationCentrePreferencesDto, PaneStateDto, PersistedFilterDto, PhotosViewSettingsDto,
    SortDescriptorDto, SortDirectionDto, SplitAxisDto, TabStateDto, WorkspaceDto,
    WorkspaceLayoutDto, WorkspaceSummaryDto,
};
pub use workspace_command::{
    DirectoryViewPatchDto, ForgetFolderViewRequestDto, NavigationModeDto, QuickFilterPatchDto,
    WorkspaceCommandDto,
};
