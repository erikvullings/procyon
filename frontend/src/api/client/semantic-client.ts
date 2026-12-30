import type {
  AcceptSemanticInstallationOfferRequest,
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
  AttachSemanticVocabularyRequest,
  BestSentence,
  BestSentenceRequest,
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
  CorpusThemeSources,
  CorpusThemeStatus,
  CorpusThemesResponse,
  CreateSemanticIndexRemovalPlanRequest,
  CreateSemanticInstallationOfferRequest,
  DeleteLlmProfileRequest,
  DeleteRagConversationRequest,
  DeleteSemanticVocabularyImpact,
  DetectedLlmServer,
  DocumentSummary,
  DocumentSummaryPreview,
  ExecuteKnowledgeSearchRequest,
  ExportCaseRequest,
  ExportCorpusThemesRequest,
  ExportCorpusThemesResponse,
  ExportedCase,
  FileApprovalAnswer,
  FileAssistantEvent,
  FileAssistantRequest,
  GenerateDocumentSummaryRequest,
  GeneratedImageBytes,
  GenerateImagesRequest,
  GenerateKnowledgeAnswerRequest,
  GenerateRagAnswerRequest,
  GenerateRagAnswerResponse,
  GetCorpusThemeSourcesRequest,
  GetCorpusThemeStatusRequest,
  GetDocumentSummaryRequest,
  GetSemanticFolderStatusRequest,
  ImageBatch,
  ImageGenerationProgress,
  ImagePrompt,
  ImportSemanticLocalModelRequest,
  InspectSemanticJsonlRequest,
  InstallSemanticWorkerPatchRequest,
  KnowledgeAnswer,
  KnowledgeCapabilities,
  KnowledgeQueryInterpretation,
  KnowledgeRoot,
  KnowledgeSearchPlan,
  KnowledgeSearchResult,
  KnowledgeSourceLocation,
  LabellingJobs,
  ListCasesRequest,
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
  ManifestCheck,
  McpServerStatus,
  MoveSemanticDataRequest,
  OverruleStanceRequest,
  ParseKnowledgeQueryRequest,
  PlanKnowledgeSearchRequest,
  PlanSemanticExclusionRequest,
  PlanSemanticModelMigrationRequest,
  PreviewDocumentSummaryRequest,
  PreviewRagRequest,
  PreviewSemanticEnrolmentRequest,
  ProposedConcept,
  ProposeThemeConceptRequest,
  RagPreview,
  RecordAnalystDecisionRequest,
  RememberAgentLessonRequest,
  ResolvedRagCitation,
  ResolveKnowledgeSourceRequest,
  ResolveRagCitationRequest,
  ResumeSemanticCleanupRequest,
  ReviewConceptCandidateRequest,
  RewindAgentFilesRequest,
  SampleConceptHitsRequest,
  SavedRagConversation,
  SaveGeneratedImageRequest,
  SaveGeneratedImageResponse,
  SaveLlmProfileRequest,
  SaveLlmRoleRequest,
  SaveRagConversationRequest,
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
  SkosDocument,
  Stance,
  StanceJobRequest,
  StanceJobStatus,
  StartSemanticOcrRemediationRequest,
  ThemeGaps,
  ThemeGapsRequest,
  UninstallSemanticComponentsRequest,
  UpdateCaseRequest,
  UpdateGemmaMediaRequest,
  UpdateSemanticEligibilityOverridesRequest,
  UpdateSemanticRootWorkspacesRequest,
  VerifyConceptHitsRequest,
  VerifyConceptHitsResponse,
  VerifyManifestRequest,
  VocabularyThemesResponse,
  WorkspaceId,
} from '../../models';

/**
 * Semantic components, library, vocabularies, OCR, LLM profiles, corpus, RAG and knowledge search.
 */
export interface SemanticClient {
  acceptSemanticComponentInstallationOffer(
    request: AcceptSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallReceipt>;

  /** Binds a role to an endpoint, model and cloud permission; the result is all role bindings. */
  setLlmRole(role: LlmRole, request: SaveLlmRoleRequest, signal?: AbortSignal): Promise<LlmRoles>;
  clearLlmRole(role: LlmRole, signal?: AbortSignal): Promise<LlmRoles>;
  listLlmRoles(signal?: AbortSignal): Promise<LlmRoles>;
  /** Classifies an endpoint URL with the backend's rule; the editor never re-derives it. */
  classifyLlmEndpoint(baseUrl: string, signal?: AbortSignal): Promise<LlmEndpointLocality>;
  /** Records consent for the profile's current cloud host, from the endpoint editor. */
  grantLlmProfileConsent(profileId: string, signal?: AbortSignal): Promise<LlmProfile>;
  activateLlmProfile(
    profileId: string,
    consent: boolean,
    signal?: AbortSignal,
  ): Promise<LlmProfile>;

  /** Discovers labelled themes across the authorized chunks of a scope. */
  analyzeCorpusThemes(
    request: AnalyzeCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemesResponse>;

  /**
   * Groups the documents of a scope by the concepts of a device SKOS vocabulary: which concepts
   * occur, how often, and in which documents. Reads the stored concept labelling.
   */
  analyzeVocabularyThemes(
    request: AnalyzeVocabularyThemesRequest,
    signal?: AbortSignal,
  ): Promise<VocabularyThemesResponse>;

  /** Draws or re-reads a seeded, stratified sample for per-concept precision review. */
  sampleConceptHits(
    request: SampleConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<ConceptReviewSample>;

  /** Starts verifying the best concept passages with an LLM profile. */
  verifyConceptHits(
    request: VerifyConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<VerifyConceptHitsResponse>;

  /** Progress of the latest stance verification job of a vocabulary. */
  getThemeGaps(request: ThemeGapsRequest, signal?: AbortSignal): Promise<ThemeGaps>;
  proposeThemeConcept(
    request: ProposeThemeConceptRequest,
    signal?: AbortSignal,
  ): Promise<ProposedConcept>;
  listCases(request: ListCasesRequest, signal?: AbortSignal): Promise<readonly Case[]>;
  updateCase(request: UpdateCaseRequest, signal?: AbortSignal): Promise<Case>;
  exportCase(request: ExportCaseRequest, signal?: AbortSignal): Promise<ExportedCase>;
  verifyCaseManifest(request: VerifyManifestRequest, signal?: AbortSignal): Promise<ManifestCheck>;
  analyzeConceptCounts(
    request: ConceptAnalysisRequest,
    signal?: AbortSignal,
  ): Promise<ConceptAnalysis>;
  listConceptRecords(request: ConceptRecordsRequest, signal?: AbortSignal): Promise<ConceptRecords>;
  findBestSentence(request: BestSentenceRequest, signal?: AbortSignal): Promise<BestSentence>;
  getLabellingJobs(signal?: AbortSignal): Promise<LabellingJobs>;
  cancelLabellingJob(
    request: CancelLabellingJobRequest,
    signal?: AbortSignal,
  ): Promise<LabellingJobs>;
  getStanceJobStatus(request: StanceJobRequest, signal?: AbortSignal): Promise<StanceJobStatus>;

  /** Stops the job; verdicts already stored stay. */
  cancelStanceJob(request: StanceJobRequest, signal?: AbortSignal): Promise<StanceJobStatus>;

  /** Replaces a model's stance on one passage with the person's own. */
  overruleStance(request: OverruleStanceRequest, signal?: AbortSignal): Promise<Stance>;

  /** Records Confirm, Reject, or Reassign on an exact vocabulary passage identity. */
  recordAnalystDecision(
    request: RecordAnalystDecisionRequest,
    signal?: AbortSignal,
  ): Promise<AnalystDecisionAck>;

  /** Applies confirmed/rejected passages as examples and updates the vocabulary revision. */
  applyAnalystExamples(
    request: ApplyAnalystExamplesRequest,
    signal?: AbortSignal,
  ): Promise<ApplyAnalystExamplesResponse>;

  /**
   * Exports the themes of a scope to a file written through the destination provider
   * (Markdown, Word or SKOS). Passages and document titles are included only on request.
   */
  exportCorpusThemes(
    request: ExportCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<ExportCorpusThemesResponse>;

  attachSemanticVocabulary(
    request: AttachSemanticVocabularyRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary>;

  /** Cancels a running or not-yet-started knowledge answer by request id. */
  cancelKnowledgeAnswer(request: CancelKnowledgeAnswerRequest, signal?: AbortSignal): Promise<void>;

  /** Cancels a running or not-yet-started knowledge search by request id. */
  cancelKnowledgeSearch(request: CancelKnowledgeSearchRequest, signal?: AbortSignal): Promise<void>;

  cancelSemanticOcrRemediation(jobId: string, signal?: AbortSignal): Promise<SemanticOcrJob>;

  checkpointSemanticComponentModelMigration(
    request: CheckpointSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress>;

  cloneLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfile>;

  completeSemanticComponentModelMigration(
    request: CompleteSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelSelection>;

  confirmSemanticComponentIndexRemoval(
    request: ConfirmSemanticIndexRemovalRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalReceipt>;

  confirmSemanticComponentModelMigration(
    request: ConfirmSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress>;

  confirmSemanticEnrolment(
    request: ConfirmSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;

  confirmSemanticExclusion(
    request: ConfirmSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;

  createLlmProfile(request: SaveLlmProfileRequest, signal?: AbortSignal): Promise<LlmProfile>;

  createSemanticComponentIndexRemovalPlan(
    request: CreateSemanticIndexRemovalPlanRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalPlan>;

  createSemanticComponentInstallationOffer(
    request: CreateSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallationOffer>;

  deleteLlmProfile(
    profileId: string,
    request: DeleteLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<void>;

  deleteRagConversation(request: DeleteRagConversationRequest, signal?: AbortSignal): Promise<void>;

  deleteSemanticVocabulary(
    vocabularyId: string,
    confirmAffected: boolean,
    signal?: AbortSignal,
  ): Promise<DeleteSemanticVocabularyImpact>;

  discoverLlmProfileDraftModelLimits(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmModelLimits>;

  discoverLlmProfileDraftModels(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<string[]>;

  discoverLlmProfileModels(profileId: string, signal?: AbortSignal): Promise<string[]>;

  /**
   * Executes one search-only knowledge retrieval. Aborting `signal` must also
   * cancel the backend search identified by `request.requestId`, so both hosts
   * stop the same work rather than only dropping the response.
   */
  executeKnowledgeSearch(
    request: ExecuteKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchResult>;

  exportLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileExport>;

  exportSemanticVocabulary(vocabularyId: string, signal?: AbortSignal): Promise<string>;

  generateDocumentSummary(
    request: GenerateDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary>;

  /**
   * Generates one optional answer over an evidence set an earlier successful
   * search already displayed (task 0207).
   *
   * This never retrieves: the evidence is addressed by the fingerprint that
   * search returned, and a host that no longer retains it must fail with the
   * typed `knowledgeEvidenceRefreshRequired` code rather than searching again.
   * Aborting `signal` must also cancel the backend generation identified by
   * `request.requestId`, exactly as `executeKnowledgeSearch` does.
   */
  generateKnowledgeAnswer(
    request: GenerateKnowledgeAnswerRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeAnswer>;

  generateRagAnswer(
    request: GenerateRagAnswerRequest,
    signal?: AbortSignal,
  ): Promise<GenerateRagAnswerResponse>;

  /** Lists the authorized sources contributing to one theme, to scope a follow-up search. */
  getCorpusThemeSources(
    request: GetCorpusThemeSourcesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeSources>;

  /** Reports whether themes are meaningful for a scope and its current index revision. */
  getCorpusThemeStatus(
    request: GetCorpusThemeStatusRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeStatus>;

  getDocumentSummary(
    request: GetDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary | null>;

  getGemmaLibrarySetup(
    signal?: AbortSignal,
  ): Promise<import('../../models/semantic-components').GemmaLibrarySetup | null>;

  /**
   * Reports full-text, semantic and answer-generation availability
   * independently (task 0206, ADR 0012). Knowledge search stays usable when
   * `answerGeneration` is `false`; hosts must never gate search on it.
   */
  getKnowledgeCapabilities(signal?: AbortSignal): Promise<KnowledgeCapabilities>;

  getSemanticComponentCapabilities(signal?: AbortSignal): Promise<SemanticComponentCapabilities>;

  getSemanticComponentStatus(signal?: AbortSignal): Promise<SemanticComponentStatus>;

  getSemanticFolderStatus(
    request: GetSemanticFolderStatusRequest,
    signal?: AbortSignal,
  ): Promise<SemanticFolderStatus>;

  getSemanticLibraryCapabilities(signal?: AbortSignal): Promise<SemanticLibraryCapabilities>;

  getSemanticLibraryStatus(signal?: AbortSignal): Promise<SemanticLibraryStatus>;

  getSemanticOcrStatus(signal?: AbortSignal): Promise<SemanticOcrStatus>;

  importSemanticComponentLocalModel(
    request: ImportSemanticLocalModelRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan>;

  /** What a SKOS file holds, without importing it. */
  inspectSemanticVocabulary(document: string, signal?: AbortSignal): Promise<SkosDocument>;
  /** Imports a vocabulary file; `scheme` picks one of its concept schemes. */
  importSemanticVocabulary(
    document: string,
    scheme?: string,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary>;

  updateSemanticVocabularyLabelling(
    request: import('../../models/semantic-vocabulary').UpdateSemanticVocabularyLabellingRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary>;

  initializeGemmaLibrary(
    request: import('../../models/semantic-components').InitializeGemmaLibraryRequest,
    signal?: AbortSignal,
  ): Promise<void>;

  installSemanticComponentWorkerPatch(
    request: InstallSemanticWorkerPatchRequest,
    signal?: AbortSignal,
  ): Promise<SemanticWorkerPatchResponse>;

  /** Lists the indexed roots a knowledge search may be scoped to. */
  listKnowledgeRoots(
    request: ListKnowledgeRootsRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeRoot[]>;

  getLlmDiscoveryStatus(signal?: AbortSignal): Promise<LlmDiscoveryStatus>;
  detectLocalLlmServers(signal?: AbortSignal): Promise<DetectedLlmServer[]>;
  chooseLlmDiscovery(choice: LlmDiscoveryChoice, signal?: AbortSignal): Promise<void>;
  listLlmProfilePresets(signal?: AbortSignal): Promise<LlmProfilePreset[]>;

  listLlmProfiles(signal?: AbortSignal): Promise<LlmProfile[]>;

  /** Streams the next reply: `onEvent` gets fragments, then one `done` or `failed`. */
  streamFileAssistantReply(
    request: FileAssistantRequest,
    onEvent: (event: FileAssistantEvent) => void,
    signal?: AbortSignal,
  ): Promise<void>;

  /** Stops a running file-assistant reply; events that follow are not delivered to the caller. */
  cancelFileAssistantReply(requestId: string): Promise<void>;

  /** Saved chat conversations of a workspace, most recently changed first (task 0324). */
  listChatConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversationSummary[]>;

  createChatConversation(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<ChatConversation>;

  getChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation>;

  renameChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    title: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation>;

  /** The skills a chat can invoke with `/name`: the folder's, the person's own and the notes (task 0377). */
  chatSkills(folder: string | undefined, signal?: AbortSignal): Promise<readonly ChatSkill[]>;

  /**
   * The turns of a chat conversation (its id) or terminal session that changed files, oldest
   * first (task 0397).
   */
  listAgentCheckpoints(key: string, signal?: AbortSignal): Promise<readonly AgentCheckpoint[]>;
  /** Which agent tools lose the most time, over the last 30 days (task 0408): counts only. */
  getAgentFriction(signal?: AbortSignal): Promise<AgentFrictionReport>;
  /**
   * The lessons the assistants learned, kept as notes in `lessons/` of the notes folder, with
   * their status and statistics (task 0410). Listed while learning is off, too.
   */
  listAgentLessons(signal?: AbortSignal): Promise<AgentLessons>;
  /** "Remember this": an active lesson in the person's words (task 0410). */
  rememberAgentLesson(
    request: RememberAgentLessonRequest,
    signal?: AbortSignal,
  ): Promise<AgentLesson>;
  /** Activates or retires one lesson (task 0410). */
  setAgentLessonStatus(
    id: string,
    status: AgentLessonStatus,
    signal?: AbortSignal,
  ): Promise<AgentLesson>;
  /** Deletes one lesson's note (task 0410). */
  deleteAgentLesson(id: string, signal?: AbortSignal): Promise<void>;

  /**
   * Puts back the files the agent changed from a turn on. A file edited since is reported and
   * nothing is written, unless `force` is set (task 0397).
   */
  rewindAgentFiles(
    request: RewindAgentFilesRequest,
    signal?: AbortSignal,
  ): Promise<AgentRewindReport>;

  /** The paths under a chat's folder, for `@` completion (task 0377). */
  chatFiles(folder: string, signal?: AbortSignal): Promise<ChatFiles>;

  /** A new conversation with the first `keep` messages of another; the original is unchanged. */
  forkChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation>;

  /** Drops the messages from `keep` on, in place; the conversation keeps its id. */
  rewindChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation>;

  deleteChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<void>;

  /**
   * Streams the next reply in a conversation through the chat role. The person's message is saved
   * first; the reply is saved only when it completes. Never prompts for consent.
   */
  streamChatReply(
    request: ChatReplyRequest,
    onEvent: (event: ChatReplyEvent) => void,
    signal?: AbortSignal,
  ): Promise<void>;

  /** Stops a running chat reply; events that follow are not delivered to the caller. */
  cancelChatReply(requestId: string): Promise<void>;

  /**
   * Answers a file change a reply waits for (task 0371); `false` when nothing waits for it any
   * more because the reply ended or was stopped.
   */
  decideFileApproval(answer: FileApprovalAnswer): Promise<boolean>;

  /** Where each configured MCP server stands (task 0370). */
  mcpServerStatus(): Promise<McpServerStatus[]>;

  /**
   * Keeps a secret value of an MCP server in the credential store and returns the reference to put
   * in its settings (task 0370). The value is never sent back.
   */
  storeMcpSecret(label: string, value: string): Promise<string>;

  /**
   * Deletes a secret stored for an MCP server that was never saved (task 0370), so abandoning the
   * settings leaves nothing behind. A secret a saved server uses is left alone; `false` then.
   */
  discardMcpSecret(secret: string): Promise<boolean>;

  /**
   * Asks the image role's endpoint for a bounded batch (task 0325). Nothing is written to disk: the
   * backend holds the bytes until each image is saved or the batch is discarded.
   */
  generateImages(request: GenerateImagesRequest, signal?: AbortSignal): Promise<ImageBatch>;

  /**
   * How far one running generation has got, as its endpoint reported it (task 0325). `undefined`
   * means the endpoint has said nothing about its work, which is how most of them answer.
   */
  imageGenerationProgress(
    requestId: string,
    signal?: AbortSignal,
  ): Promise<ImageGenerationProgress | undefined>;

  /** The remembered image prompts with their settings, most recently used first. */
  listImagePrompts(signal?: AbortSignal): Promise<ImagePrompt[]>;

  /**
   * Remembers a prompt. A blank title is derived by the backend; a prompt matching an earlier one in
   * everything but identity refreshes that entry instead of adding another.
   */
  saveImagePrompt(prompt: ImagePrompt, signal?: AbortSignal): Promise<ImagePrompt>;

  /** Forgets one remembered prompt. */
  deleteImagePrompt(promptId: string, signal?: AbortSignal): Promise<void>;

  /** Stops a running generation. */
  cancelImageGeneration(requestId: string): Promise<void>;

  /** The stored bytes of one generated image: the preview, or the original for a save. */
  generatedImageBytes(
    generationId: string,
    imageId: string,
    original: boolean,
    signal?: AbortSignal,
  ): Promise<GeneratedImageBytes>;

  /**
   * Writes one stored image through its provider. An existing file is refused unless `overwrite` is
   * set, which the person has to ask for explicitly.
   */
  saveGeneratedImage(
    request: SaveGeneratedImageRequest,
    signal?: AbortSignal,
  ): Promise<SaveGeneratedImageResponse>;

  /** Drops a batch from the backend's short-lived store without saving any of its images. */
  discardImageBatch(generationId: string, signal?: AbortSignal): Promise<void>;

  listSavedRagConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation[]>;

  listSemanticComponentProfiles(signal?: AbortSignal): Promise<SemanticModelProfile[]>;

  listSemanticVocabularies(signal?: AbortSignal): Promise<readonly SemanticVocabulary[]>;

  moveSemanticComponentData(
    request: MoveSemanticDataRequest,
    signal?: AbortSignal,
  ): Promise<SemanticDataMoveReceipt>;

  /**
   * Interprets composer or DSL text deterministically. The text is never sent
   * to an LLM, and parsing never resolves authorization.
   */
  parseKnowledgeQuery(
    request: ParseKnowledgeQueryRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeQueryInterpretation>;

  pauseSemanticComponentIndexing(signal?: AbortSignal): Promise<void>;

  pauseSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;

  /** Builds the deterministic retrieval plan without executing it. */
  planKnowledgeSearch(
    request: PlanKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchPlan>;

  planSemanticComponentModelMigration(
    request: PlanSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan>;

  planSemanticExclusion(
    request: PlanSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticExclusionPlan>;

  previewDocumentSummary(
    request: PreviewDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummaryPreview>;

  previewRag(request: PreviewRagRequest, signal?: AbortSignal): Promise<RagPreview>;

  /** Lists the keys of a visible `.jsonl` file and suggests which ones to index. */
  inspectSemanticJsonlFile(
    request: InspectSemanticJsonlRequest,
    signal?: AbortSignal,
  ): Promise<SemanticJsonlInspection>;

  previewSemanticEnrolment(
    request: PreviewSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticEnrolmentPreview>;

  /** Resolves one opaque evidence source into an exact navigable location. */
  resolveKnowledgeSource(
    request: ResolveKnowledgeSourceRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSourceLocation>;

  resolveRagCitation(
    request: ResolveRagCitationRequest,
    signal?: AbortSignal,
  ): Promise<ResolvedRagCitation>;

  resumeSemanticCleanup(
    request: ResumeSemanticCleanupRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;

  resumeSemanticComponentIndexing(signal?: AbortSignal): Promise<void>;

  resumeSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;

  reviewSemanticConceptCandidate(
    request: ReviewConceptCandidateRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary>;

  saveRagConversation(
    request: SaveRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation>;

  setSemanticOcrConsent(enabled: boolean, signal?: AbortSignal): Promise<SemanticOcrStatus>;

  setSemanticOcrReplaceOriginal(enabled: boolean, signal?: AbortSignal): Promise<SemanticOcrStatus>;

  startSemanticOcrRemediation(
    request: StartSemanticOcrRemediationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticOcrJob>;

  testLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileTestResult>;

  uninstallSemanticComponents(
    request: UninstallSemanticComponentsRequest,
    signal?: AbortSignal,
  ): Promise<SemanticUninstallReceipt>;

  updateGemmaMedia(
    request: UpdateGemmaMediaRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;

  /**
   * Re-reads an enrolled folder and re-runs its indexing (failed files, files needing OCR). It
   * does something only where `SemanticLibraryStatus.indexingManaged` is true; elsewhere the host
   * accepts it and records nothing new, so callers offer it only on such a host.
   */
  rescanSemanticRoot(rootId: string, signal?: AbortSignal): Promise<void>;

  /** Accepts the listed indexing failures of a folder so they stop showing. Desktop only. */
  dismissSemanticFailedSources?(rootId: string, signal?: AbortSignal): Promise<void>;

  updateLlmProfile(
    profileId: string,
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmProfile>;

  updateSemanticEligibilityOverrides(
    request: UpdateSemanticEligibilityOverridesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;

  /** Chooses the workspaces a folder is available in; none selected means all workspaces. */
  updateSemanticRootWorkspaces(
    request: UpdateSemanticRootWorkspacesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus>;
}
