import type {
  AcceptSemanticInstallationOfferRequest,
  AgentCheckpoint,
  AgentFrictionReport,
  AgentLesson,
  AgentLessonStatus,
  AgentLessons,
  AgentRewindReport,
  AnalystDecision,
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
  LabellingConfig,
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
  LlmWireProtocol,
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
  RagAnswer,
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
  SemanticOcrTarget,
  SemanticUninstallReceipt,
  SemanticVocabulary,
  SemanticWorkerPatchResponse,
  SkosDocument,
  Stance,
  StanceJobRequest,
  StanceJobStatus,
  StanceVerdict,
  StartSemanticOcrRemediationRequest,
  ThemeGaps,
  ThemeGapsRequest,
  UninstallSemanticComponentsRequest,
  UpdateCaseRequest,
  UpdateGemmaMediaRequest,
  UpdateSemanticEligibilityOverridesRequest,
  UpdateSemanticRootWorkspacesRequest,
  UpdateSemanticVocabularyLabellingRequest,
  VerifyConceptHitsRequest,
  VerifyConceptHitsResponse,
  VerifyManifestRequest,
  VocabularyThemesResponse,
  WorkspaceId,
} from '../../models';
import {
  DEFAULT_LABELLING_CONFIG,
  isLabellingConfigValid,
  labellingConfigOrDefault,
} from '../../models';
import type { FacetFilterDto } from '../generated/models';
import { MockCases } from './mock-cases';
import type { MockContext } from './mock-context';
import {
  mockAnalystDecisionKey,
  mockChunkHash,
  mockConceptAnalysis,
  mockConceptPassage,
  mockConceptRecords,
  mockConceptReviewPassages,
  mockCorpusThemeStatus,
  mockCorpusThemes,
  mockDrawReviewSample,
  mockVocabularyThemes,
  mockWilsonPrecision,
} from './mock-corpus-themes';
import {
  batchIsLive,
  mockImageBatch,
  mockImageRequestProblem,
  mockImageSave,
  mockSourceProblem,
} from './mock-image-generation';
import { mockJsonDuplicateKeys, mockJsonRawNumber, parseMockJson } from './mock-json';
import {
  buildMockKnowledgeAnswer,
  executeMockKnowledgeSearch,
  mockKnowledgeCapabilities,
  mockKnowledgeRoots,
  mockKnowledgeRouteUnavailable,
  parseMockKnowledgeQuery,
  resolveMockKnowledgeSource,
} from './mock-knowledge-search';
import {
  emptySemanticDiskUse,
  installedSemanticDiskUse,
  MockClientError,
  mockCleanupCategories,
  mockSemanticIdentity,
  mockSemanticInstalledComponents,
  mockSemanticMigrationProgress,
  mockSemanticOffer,
  mockSemanticProfiles,
  mockSummaryVisualCount,
  retainedSemanticDiskUse,
  SEMANTIC_OPERATIONS,
  sameSemanticIndexCounts,
  sameSemanticOcrTarget,
  semanticLocationContains,
} from './mock-shared';
import type { SemanticClient } from './semantic-client';

/**
 * Fixture mirror of the backend rule (`fm-application` `classify_endpoint`): loopback and private LAN
 * are local, everything else is cloud. The mock has no backend, so this is the one place the rule is
 * repeated; the Rust tests are the source of truth.
 */
function mockEndpointLocality(baseUrl: string): LlmEndpointLocality {
  let url: URL;
  try {
    url = new URL(baseUrl);
  } catch {
    throw new MockClientError('invalidRequest', 'The endpoint URL is not valid');
  }
  const host = url.hostname.replace(/^\[|\]$/gu, '').toLowerCase();
  if (host === 'localhost' || host === '::1' || /^127\./u.test(host)) return 'loopback';
  if (/^(10\.|192\.168\.|169\.254\.)/u.test(host) || /^172\.(1[6-9]|2\d|3[01])\./u.test(host)) {
    return 'loopback';
  }
  const ipv6Local = host.includes(':') && (/^f[cd]/u.test(host) || /^fe[89ab]/u.test(host));
  return ipv6Local ? 'loopback' : 'cloud';
}

/** The backend's cheap title: the subject's first clause, cut at a word boundary. */
function mockPromptTitle(subject: string): string {
  const line =
    subject
      .split('\n')
      .find((text) => text.trim() !== '')
      ?.trim() ?? '';
  const clause =
    line
      .split(/[.,;:!?]/)
      .find((part) => part.trim() !== '')
      ?.trim() ?? line;
  if (clause.length <= 80) return clause;
  let title = '';
  for (const word of clause.split(/\s+/)) {
    if ((title === '' ? word : `${title} ${word}`).length > 79) break;
    title = title === '' ? word : `${title} ${word}`;
  }
  return `${title || clause.slice(0, 79)}…`;
}

/** Whether two prompts would make the same request: everything but identity, title and time. */
function sameMockPromptContent(left: ImagePrompt, right: ImagePrompt): boolean {
  const { id: _a, title: _b, updatedAt: _c, ...leftContent } = left;
  const { id: _d, title: _e, updatedAt: _f, ...rightContent } = right;
  return JSON.stringify(leftContent) === JSON.stringify(rightContent);
}

/** How many steps the mock draws when the person did not name a number. */
const MOCK_IMAGE_STEPS = 20;

/** How long the mock spends on one step, so a progress bar has time to be seen moving. */
const MOCK_IMAGE_STEP_MS = 300;

const llmPresetDefaults: Pick<LlmProfilePreset, 'model' | 'advanced' | 'capabilities'> = {
  model: '',
  advanced: {
    contextWindow: 8192,
    maximumAnswerTokens: null,
    temperature: 0.2,
    timeoutSeconds: 30,
    tlsPolicy: 'requireValidCertificate' as const,
    customHeaders: {},
  },
  capabilities: ['chatCompletions', 'modelDiscovery'],
};

const MOCK_JSONL_INSPECTION: SemanticJsonlInspection = {
  recordsSampled: 3,
  linesSkipped: 0,
  keys: [
    { key: 'channel.title', present: 3, kind: 'text', averageChars: 9, sample: 'Voorbeeld' },
    { key: 'id', present: 3, kind: 'text', averageChars: 36, sample: 'f9d5704d-9dfc-5f78' },
    { key: 'pub_date', present: 3, kind: 'number', averageChars: 0, sample: '1764201600' },
    {
      key: 'text',
      present: 3,
      kind: 'text',
      averageChars: 2400,
      sample: 'Deze chronische ziekte is wat mij betreft een communicatieziekte…',
    },
    {
      key: 'title',
      present: 3,
      kind: 'text',
      averageChars: 60,
      sample: 'De verborgen oorzaak van jouw klachten',
    },
    {
      key: 'url',
      present: 3,
      kind: 'text',
      averageChars: 43,
      sample: 'https://www.youtube.com/watch?v=XLcHvJLLaKs',
    },
    { key: 'viewsCount', present: 3, kind: 'number', averageChars: 0, sample: '12453' },
  ],
  suggestedMapping: {
    title: 'title',
    body: ['text'],
    source: 'channel.title',
    reference: 'url',
    date: 'pub_date',
    extra: [],
    keep: [],
  },
};

const MOCK_CORPUS_THEME_MODEL_ID = 'mock-embedding-model';
const MOCK_U64_MAX = (1n << 64n) - 1n;
/** The worker's default CorpusThemeConfig minimum before clustering. */
const MOCK_MIN_CORPUS_THEME_CHUNKS = 6;

/** Derives the typed analysis outcome from the same filtered population as the themes. */
function mockCorpusThemeAnalysis(facets: readonly FacetFilterDto[]): CorpusThemesResponse {
  const themes = mockCorpusThemes(facets);
  const outcome: CorpusThemesResponse['outcome'] =
    themes.chunkCount === 0
      ? 'noContent'
      : themes.chunkCount < MOCK_MIN_CORPUS_THEME_CHUNKS
        ? 'insufficientContent'
        : 'ready';
  return {
    outcome,
    modelId: MOCK_CORPUS_THEME_MODEL_ID,
    themes: outcome === 'ready' ? themes : null,
  };
}

function mockVocabularyThemeAnalysis(
  vocabularyId: string,
  facets: readonly FacetFilterDto[],
  decisions: readonly AnalystDecision[],
): VocabularyThemesResponse {
  const themes = mockVocabularyThemes(vocabularyId, facets, decisions);
  return themes.chunkCount === 0
    ? { outcome: 'noContent', themes: null }
    : { outcome: 'ready', themes };
}

function mockRecord(value: unknown, description: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new MockClientError('invalidRequest', `${description} must be an object`);
  }
  return value as Record<string, unknown>;
}

function utf8Length(value: string): number {
  return new TextEncoder().encode(value).length;
}

function compareUtf8(left: string, right: string): number {
  const leftBytes = new TextEncoder().encode(left);
  const rightBytes = new TextEncoder().encode(right);
  for (let index = 0; index < Math.min(leftBytes.length, rightBytes.length); index += 1) {
    const difference = (leftBytes[index] ?? 0) - (rightBytes[index] ?? 0);
    if (difference !== 0) return difference;
  }
  return leftBytes.length - rightBytes.length;
}

function sortedRecord<T>(source: Readonly<Record<string, T>>): Record<string, T> {
  const result = Object.create(null) as Record<string, T>;
  const entries = Object.entries(source).sort(([left], [right]) => compareUtf8(left, right));
  for (const [key, value] of entries) {
    result[key] = value;
  }
  return result;
}

function mockInvalid(message: string): never {
  throw new MockClientError('invalidRequest', message);
}

function mockStruct(
  value: unknown,
  description: string,
  recognized: readonly string[],
): Record<string, unknown> {
  const source = mockRecord(value, description);
  const duplicates = mockJsonDuplicateKeys(source);
  if (recognized.some((field) => duplicates.has(field))) {
    mockInvalid(`${description} contains a duplicate recognized field`);
  }
  return source;
}

function mockField(source: Record<string, unknown>, camel: string, snake?: string): unknown {
  const hasCamel = Object.hasOwn(source, camel);
  const hasSnake = snake !== undefined && Object.hasOwn(source, snake);
  if (hasCamel && hasSnake) {
    mockInvalid(`${camel} and ${snake ?? camel} are duplicate aliases`);
  }
  return hasCamel ? source[camel] : hasSnake ? source[snake] : undefined;
}

const CONFIG_FIELDS = [
  'spreadFactor',
  'spread_factor',
  'minScore',
  'min_score',
  'maxConceptsPerChunk',
  'max_concepts_per_chunk',
  'lexicalFuzzyDistance',
  'lexical_fuzzy_distance',
] as const;

function mockConfigValue(value: unknown): LabellingConfig {
  const source = mockStruct(value === undefined ? {} : value, 'labellingConfig', CONFIG_FIELDS);
  const number = (camel: string, snake: string, fallback: number, integer = false): number => {
    const aliased = mockField(source, camel, snake);
    const raw = aliased === undefined ? fallback : aliased;
    if (typeof raw !== 'number' || !Number.isFinite(raw)) {
      mockInvalid(`${camel} must be a finite number`);
    }
    const key = Object.hasOwn(source, camel) ? camel : snake;
    const rawNumber = mockJsonRawNumber(source, key);
    if (integer && rawNumber !== undefined && /[.eE]/u.test(rawNumber)) {
      mockInvalid(`${camel} must use integer JSON syntax`);
    }
    return raw;
  };
  const config: LabellingConfig = {
    spreadFactor: number('spreadFactor', 'spread_factor', DEFAULT_LABELLING_CONFIG.spreadFactor),
    minScore: number('minScore', 'min_score', DEFAULT_LABELLING_CONFIG.minScore),
    maxConceptsPerChunk: number(
      'maxConceptsPerChunk',
      'max_concepts_per_chunk',
      DEFAULT_LABELLING_CONFIG.maxConceptsPerChunk,
      true,
    ),
    lexicalFuzzyDistance: number(
      'lexicalFuzzyDistance',
      'lexical_fuzzy_distance',
      DEFAULT_LABELLING_CONFIG.lexicalFuzzyDistance,
      true,
    ),
  };
  if (!isLabellingConfigValid(config)) {
    mockInvalid('labellingConfig is outside the supported bounds');
  }
  return config;
}

function mockConfig(value: unknown): LabellingConfig {
  return mockConfigValue(value);
}

function mockUpdateConfig(value: unknown): LabellingConfig {
  if (value === undefined || value === null) {
    mockInvalid('labellingConfig is required');
  }
  return mockConfigValue(value);
}

function isVariationSelector(character: string): boolean {
  const code = character.codePointAt(0) ?? 0;
  return (code >= 0xfe00 && code <= 0xfe0f) || (code >= 0xe0100 && code <= 0xe01ef);
}

function isUnicodeWhitespace(character: string): boolean {
  const code = character.codePointAt(0) ?? 0;
  return (
    (code >= 0x09 && code <= 0x0d) ||
    code === 0x20 ||
    code === 0x85 ||
    code === 0xa0 ||
    code === 0x1680 ||
    (code >= 0x2000 && code <= 0x200a) ||
    code === 0x2028 ||
    code === 0x2029 ||
    code === 0x202f ||
    code === 0x205f ||
    code === 0x3000 ||
    code === 0xfeff
  );
}

function normalizedTextIsEmpty(value: string): boolean {
  const folded = value.normalize('NFD').replace(/\p{M}/gu, (character) => {
    const code = character.codePointAt(0) ?? 0;
    return isVariationSelector(character) || code === 0x20e3 ? character : '';
  });
  return Array.from(folded).every(isUnicodeWhitespace);
}

function mockUri(value: unknown): string {
  if (typeof value !== 'string') {
    throw new MockClientError('invalidRequest', 'concept uri must be a string');
  }
  if (value.startsWith('urn:')) return value;
  try {
    if (new URL(value).host !== '') return value;
  } catch {
    // The common invalid-request error below is more useful than a URL parser detail.
  }
  throw new MockClientError('invalidRequest', 'concept uri is invalid');
}

function mockVocabularyId(value: unknown): string {
  if (
    typeof value !== 'string' ||
    value.length === 0 ||
    value.length > 128 ||
    !/^[A-Za-z0-9._-]+$/u.test(value)
  ) {
    mockInvalid('vocabulary id is invalid');
  }
  return value;
}

function mockUriArray(value: unknown, description: string): string[] {
  if (value === undefined) return [];
  if (!Array.isArray(value)) {
    throw new MockClientError('invalidRequest', `${description} must be an array`);
  }
  return Array.from(new Set(value.map((entry) => mockUri(entry)))).sort(compareUtf8);
}

function mockLanguage(language: string): void {
  if (
    language !== 'und' &&
    (language.length === 0 || language.length > 35 || !/^[A-Za-z0-9-]+$/u.test(language))
  ) {
    throw new MockClientError('invalidRequest', `Invalid language tag: ${language}`);
  }
}

function mockText(value: unknown, lexical: boolean): string {
  if (typeof value !== 'string' || normalizedTextIsEmpty(value) || value.includes('\0')) {
    throw new MockClientError('invalidRequest', 'labels must be non-empty strings');
  }
  const bytes = utf8Length(value);
  if (bytes > 32 * 1024 || (lexical && bytes > 256)) {
    throw new MockClientError(
      'invalidRequest',
      lexical ? 'lexical labels must be at most 256 bytes' : 'label is too long',
    );
  }
  return value;
}

function mockTextMap(value: unknown, description: string): Record<string, string> {
  const source = mockRecord(value, description);
  const result = Object.create(null) as Record<string, string>;
  for (const [language, text] of Object.entries(source)) {
    mockLanguage(language);
    result[language] = mockText(text, false);
  }
  return sortedRecord(result);
}

function mockStringArray(value: unknown, lexical = false): string[] {
  if (!Array.isArray(value)) {
    throw new MockClientError('invalidRequest', 'label arrays must be arrays');
  }
  return value.map((entry) => mockText(entry, lexical));
}

function mockLabels(
  altValue: unknown,
  exactValue: unknown,
): { altLabels: Record<string, string[]>; exactAltLabels: Record<string, string[]> } {
  const altLabels = Object.create(null) as Record<string, string[]>;
  const exactAltLabels = Object.create(null) as Record<string, string[]>;
  const consume = (value: unknown, forceExact: boolean): void => {
    if (value === undefined) return;
    const labels = mockRecord(value, 'altLabels');
    for (const [language, entries] of Object.entries(labels)) {
      mockLanguage(language);
      if (!Array.isArray(entries)) {
        throw new MockClientError('invalidRequest', 'altLabels must contain arrays');
      }
      for (const entry of entries) {
        let text: string;
        let exact = forceExact;
        if (typeof entry === 'string') {
          text = entry;
        } else {
          const detailed = mockStruct(entry, 'alt label', ['text', 'label', 'exact']);
          if (detailed.exact !== undefined && typeof detailed.exact !== 'boolean') {
            throw new MockClientError('invalidRequest', 'alt label exact must be a boolean');
          }
          const rawText = mockField(detailed, 'text', 'label');
          text = mockText(rawText, false);
          exact ||= detailed.exact === true;
        }
        text = mockText(text, exact);
        const target = exact ? exactAltLabels : altLabels;
        const labels = Object.hasOwn(target, language) ? target[language] : [];
        if (labels === undefined) mockInvalid('label accumulator is invalid');
        labels.push(text);
        target[language] = labels;
      }
    }
  };
  // Match the backend's canonical order: explicit exactAltLabels first, then detailed exact
  // labels from altLabels, independently for each language.
  consume(exactValue, true);
  consume(altValue, false);
  return {
    altLabels: sortedRecord(altLabels),
    exactAltLabels: sortedRecord(exactAltLabels),
  };
}

const MAX_VOCABULARY_SOURCE_BYTES = 16 * 1024 * 1024;
const MAX_EXTENSION_BYTES = 256 * 1024;

function mockExtensions(value: unknown): Record<string, unknown> {
  const source = value === undefined ? {} : mockRecord(value, 'extensions');
  const result = Object.create(null) as Record<string, unknown>;
  for (const [uri, extension] of Object.entries(source)) {
    mockUri(uri);
    let serialized: string | undefined;
    try {
      serialized = JSON.stringify(extension);
    } catch {
      throw new MockClientError('invalidRequest', 'extension must be JSON serializable');
    }
    if (serialized === undefined || utf8Length(serialized) > MAX_EXTENSION_BYTES) {
      throw new MockClientError('invalidRequest', 'extension exceeds the 256 KiB limit');
    }
    result[uri] = extension;
  }
  return sortedRecord(result);
}

function mockValidateRelationships(
  concepts: ReadonlyArray<SemanticVocabulary['concepts'][number]>,
): void {
  const byUri = new Map(concepts.map((concept) => [concept.uri, concept]));
  const invalid = (message: string): never => {
    throw new MockClientError('invalidRequest', message);
  };
  for (const concept of concepts) {
    for (const target of [...concept.broader, ...concept.narrower, ...concept.related]) {
      if (target === concept.uri || !byUri.has(target)) {
        invalid(`relationship from ${concept.uri} points to missing or self concept ${target}`);
      }
    }
    for (const narrower of concept.narrower) {
      if (!byUri.get(narrower)?.broader.includes(concept.uri)) {
        invalid(`broader/narrower relationship ${concept.uri} -> ${narrower} is not reciprocal`);
      }
    }
    for (const broader of concept.broader) {
      if (!byUri.get(broader)?.narrower.includes(concept.uri)) {
        invalid(`broader/narrower relationship ${broader} -> ${concept.uri} is not reciprocal`);
      }
    }
  }
  const complete = new Set<string>();
  const visiting = new Set<string>();
  const visit = (uri: string): void => {
    if (complete.has(uri)) return;
    if (visiting.has(uri)) invalid(`broader hierarchy contains a cycle at ${uri}`);
    visiting.add(uri);
    for (const broader of byUri.get(uri)?.broader ?? []) visit(broader);
    visiting.delete(uri);
    complete.add(uri);
  };
  for (const uri of byUri.keys()) visit(uri);
}

function mockConcept(value: unknown): SemanticVocabulary['concepts'][number] {
  const concept = mockStruct(value, 'concept', [
    'uri',
    'prefLabels',
    'altLabels',
    'exactAltLabels',
    'exact_alt_labels',
    'definitions',
    'scopeNotes',
    'example',
    'hiddenLabel',
    'procyonNegativeExample',
    'broader',
    'narrower',
    'related',
    'extensions',
  ]);
  const uri = mockUri(concept.uri);
  const prefLabels = mockTextMap(concept.prefLabels, 'prefLabels');
  if (Object.keys(prefLabels).length === 0) {
    throw new MockClientError('invalidRequest', 'prefLabels must not be empty');
  }
  const { altLabels, exactAltLabels } = mockLabels(
    mockField(concept, 'altLabels'),
    mockField(concept, 'exactAltLabels', 'exact_alt_labels'),
  );
  const hiddenValue = mockField(concept, 'hiddenLabel');
  const hiddenLabel = hiddenValue === undefined ? [] : mockStringArray(hiddenValue, true);
  const definitions = mockTextMap(
    concept.definitions === undefined ? {} : concept.definitions,
    'definitions',
  );
  const scopeNotes = mockTextMap(
    concept.scopeNotes === undefined ? {} : concept.scopeNotes,
    'scopeNotes',
  );
  const examples = concept.example === undefined ? [] : mockStringArray(concept.example, false);
  const negativeExamples =
    concept.procyonNegativeExample === undefined
      ? []
      : mockStringArray(concept.procyonNegativeExample, false);
  const broader = mockUriArray(concept.broader, 'broader');
  const narrower = mockUriArray(concept.narrower, 'narrower');
  const related = mockUriArray(concept.related, 'related');
  return {
    uri,
    prefLabels,
    altLabels,
    exactAltLabels,
    definitions,
    scopeNotes,
    example: examples,
    hiddenLabel,
    procyonNegativeExample: negativeExamples,
    broader,
    narrower,
    related,
    extensions: mockExtensions(concept.extensions),
  } as SemanticVocabulary['concepts'][number];
}

function mockVocabulary(source: string): SemanticVocabulary {
  if (typeof source !== 'string' || utf8Length(source) > MAX_VOCABULARY_SOURCE_BYTES) {
    throw new MockClientError('invalidRequest', 'vocabulary document exceeds the 16 MiB limit');
  }
  let parsed: Record<string, unknown>;
  try {
    parsed = mockStruct(parseMockJson(source), 'vocabulary', [
      'format',
      'id',
      'name',
      'concepts',
      'extensions',
      'labellingConfig',
      'labelling_config',
    ]);
  } catch (cause) {
    if (cause instanceof MockClientError) throw cause;
    throw new MockClientError('invalidRequest', 'vocabulary JSON is malformed');
  }
  if (parsed.format !== 'procyon-skos-1') {
    throw new MockClientError('invalidRequest', 'unsupported SKOS format');
  }
  if (
    typeof parsed.id !== 'string' ||
    parsed.id.length === 0 ||
    parsed.id.length > 128 ||
    !/^[A-Za-z0-9._-]+$/u.test(parsed.id) ||
    typeof parsed.name !== 'string'
  ) {
    throw new MockClientError('invalidRequest', 'vocabulary id and name are required');
  }
  mockText(parsed.name, false);
  if (
    !Array.isArray(parsed.concepts) ||
    parsed.concepts.length === 0 ||
    parsed.concepts.length > 100_000
  ) {
    throw new MockClientError('invalidRequest', 'vocabulary concepts must be a non-empty array');
  }
  const extensions = mockExtensions(parsed.extensions);
  const concepts = parsed.concepts
    .map(mockConcept)
    .sort((left, right) => compareUtf8(left.uri, right.uri));
  const conceptUris = new Set<string>();
  for (const concept of concepts) {
    if (conceptUris.has(concept.uri)) {
      throw new MockClientError('invalidRequest', 'duplicate concept uri');
    }
    conceptUris.add(concept.uri);
  }
  mockValidateRelationships(concepts);
  return {
    id: parsed.id,
    name: parsed.name,
    concepts,
    extensions,
    workspaceIds: [],
    rootIds: [],
    reviewQueue: [],
    revision: 1,
    labellingConfig: mockConfig(mockField(parsed, 'labellingConfig', 'labelling_config')),
  };
}

const stanceKey = (vocabularyId: string, conceptUri: string, chunkHash: string): string =>
  JSON.stringify([vocabularyId, conceptUri, chunkHash]);

export class MockSemanticClient implements SemanticClient {
  private readonly cases = new MockCases();
  /** Latest analyst decision per (vocabulary, original concept, record, content hash). */
  private readonly analystDecisions = new Map<string, AnalystDecision>();
  /** Current stored review cohort per vocabulary, original concept, and facet scope. */
  private readonly reviewSamples = new Map<string, ConceptReviewSample>();
  private reviewSeedSequence = 1;
  /** Stance verdicts per (vocabulary, original concept, content hash). */
  private readonly stanceVerdicts = new Map<string, StanceVerdict>();
  private stanceStatus: StanceJobStatus | undefined;
  /** How far each generation the mock is drawing has got, counted from when it started. */
  private readonly imageProgress = new Map<string, { startedAt: number; total: number }>();
  /** The lessons the mock assistants learned, newest first (task 0410). */
  private readonly lessons: AgentLesson[] = [];

  constructor(private readonly ctx: MockContext) {}

  getSemanticComponentCapabilities(signal?: AbortSignal): Promise<SemanticComponentCapabilities> {
    return this.ctx.perform('getSemanticComponentCapabilities', signal, () =>
      this.ctx.semanticStatus.lifecycle.state === 'unavailable'
        ? {
            authority: 'unavailable',
            operations: [],
            runtimeExecutableDownload: 'unavailable',
          }
        : {
            authority: 'deterministicMock',
            operations: [...SEMANTIC_OPERATIONS],
            runtimeExecutableDownload: 'simulated',
          },
    );
  }

  getSemanticOcrStatus(signal?: AbortSignal): Promise<SemanticOcrStatus> {
    return this.ctx.perform('getSemanticOcrStatus', signal, () => {
      if (this.ctx.semanticOcrAutoAdvance) this.ctx.advanceSemanticOcrJobs();
      return structuredClone(this.ctx.semanticOcrStatus);
    });
  }

  setSemanticOcrConsent(enabled: boolean, signal?: AbortSignal): Promise<SemanticOcrStatus> {
    return this.ctx.perform('setSemanticOcrConsent', signal, () => {
      if (enabled && this.ctx.semanticOcrStatus.availability.state !== 'available') {
        throw new MockClientError('unavailable', 'OCRmyPDF is unavailable');
      }
      this.ctx.semanticOcrStatus = {
        ...this.ctx.semanticOcrStatus,
        enabled,
        replaceOriginal: enabled && this.ctx.semanticOcrStatus.replaceOriginal,
        jobs: enabled
          ? this.ctx.semanticOcrStatus.jobs
          : this.ctx.semanticOcrStatus.jobs.map((job) =>
              job.state === 'queued' || job.state === 'running'
                ? { ...job, state: 'cancelled', updatedAtMs: Date.now() }
                : job,
            ),
      };
      return structuredClone(this.ctx.semanticOcrStatus);
    });
  }

  setSemanticOcrReplaceOriginal(
    enabled: boolean,
    signal?: AbortSignal,
  ): Promise<SemanticOcrStatus> {
    return this.ctx.perform('setSemanticOcrReplaceOriginal', signal, () => {
      if (enabled && !this.ctx.semanticOcrStatus.enabled) {
        throw new MockClientError('disabled', 'OCR remediation is disabled');
      }
      this.ctx.semanticOcrStatus = { ...this.ctx.semanticOcrStatus, replaceOriginal: enabled };
      return structuredClone(this.ctx.semanticOcrStatus);
    });
  }

  startSemanticOcrRemediation(
    request: StartSemanticOcrRemediationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticOcrJob> {
    return this.ctx.perform('startSemanticOcrRemediation', signal, () => {
      if (!this.ctx.semanticOcrStatus.enabled) {
        throw new MockClientError('disabled', 'OCR remediation is disabled');
      }
      if (this.ctx.semanticOcrStatus.availability.state !== 'available') {
        throw new MockClientError('unavailable', 'OCRmyPDF is unavailable');
      }
      const reported = this.ctx.semanticOcrStatus.reportedFiles;
      let targets: readonly SemanticOcrTarget[];
      switch (request.scope) {
        case 'oneFile':
          targets = [request.file];
          break;
        case 'selectedFiles':
          targets = request.files;
          break;
        case 'enrolledRoot':
          targets = reported.filter((target) => target.rootId === request.rootId);
          break;
        case 'allReported':
          targets = reported;
          break;
      }
      if (targets.length === 0) {
        throw new MockClientError('nothingToRemediate', 'No files currently require OCR');
      }
      if (
        targets.some(
          (target) => !reported.some((candidate) => sameSemanticOcrTarget(candidate, target)),
        )
      ) {
        throw new MockClientError(
          'unreportedTarget',
          'The requested file is not currently reported as requiring OCR',
        );
      }
      const unique = targets.filter(
        (target, index) =>
          targets.findIndex((candidate) => sameSemanticOcrTarget(candidate, target)) === index,
      );
      this.ctx.semanticOcrJobSequence += 1;
      const now = Date.now();
      const job: SemanticOcrJob = {
        id: `00000000-0000-4000-8000-${String(this.ctx.semanticOcrJobSequence).padStart(12, '0')}`,
        state: 'queued',
        createdAtMs: now,
        updatedAtMs: now,
        totalFiles: unique.length,
        processedFiles: 0,
        files: [],
        availabilityFailure: null,
      };
      this.ctx.semanticOcrJobTargets.set(job.id, structuredClone(unique));
      this.ctx.semanticOcrStatus = {
        ...this.ctx.semanticOcrStatus,
        jobs: [job, ...this.ctx.semanticOcrStatus.jobs],
      };
      return structuredClone(job);
    });
  }

  cancelSemanticOcrRemediation(jobId: string, signal?: AbortSignal): Promise<SemanticOcrJob> {
    return this.ctx.perform('cancelSemanticOcrRemediation', signal, () => {
      const job = this.ctx.semanticOcrStatus.jobs.find((candidate) => candidate.id === jobId);
      if (job === undefined) throw new MockClientError('notFound', 'OCR job was not found');
      const cancelled: SemanticOcrJob =
        job.state === 'queued' || job.state === 'running'
          ? { ...job, state: 'cancelled', updatedAtMs: Date.now() }
          : job;
      this.ctx.semanticOcrJobTargets.delete(jobId);
      this.ctx.semanticOcrStatus = {
        ...this.ctx.semanticOcrStatus,
        jobs: this.ctx.semanticOcrStatus.jobs.map((candidate) =>
          candidate.id === jobId ? cancelled : candidate,
        ),
      };
      return structuredClone(cancelled);
    });
  }

  getSemanticComponentStatus(signal?: AbortSignal): Promise<SemanticComponentStatus> {
    return this.ctx.perform('getSemanticComponentStatus', signal, () =>
      structuredClone(this.ctx.semanticStatus),
    );
  }

  listSemanticComponentProfiles(signal?: AbortSignal): Promise<SemanticModelProfile[]> {
    return this.ctx.perform('listSemanticComponentProfiles', signal, () => {
      this.ctx.requireSemanticAvailable();
      return mockSemanticProfiles();
    });
  }

  getGemmaLibrarySetup(
    signal?: AbortSignal,
  ): Promise<import('../../models/semantic-components').GemmaLibrarySetup | null> {
    return this.ctx.perform('getGemmaLibrarySetup', signal, () => null);
  }

  initializeGemmaLibrary(
    _request: import('../../models/semantic-components').InitializeGemmaLibraryRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('initializeGemmaLibrary', signal, () => {
      throw new MockClientError(
        'unavailable',
        'The mock host does not include a signed Gemma package.',
      );
    });
  }

  createSemanticComponentInstallationOffer(
    request: CreateSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallationOffer> {
    return this.ctx.perform('createSemanticComponentInstallationOffer', signal, () => {
      this.ctx.requireSemanticAvailable();
      this.ctx.semanticOfferSequence += 1;
      const offerId = `mock-offer-${this.ctx.semanticOfferSequence}`;
      const offer = mockSemanticOffer(offerId, request.profile);
      this.ctx.semanticOffers.set(offerId, offer);
      this.ctx.semanticStatus = {
        ...this.ctx.semanticStatus,
        lifecycle: { state: 'offered', offerId },
      };
      return structuredClone(offer);
    });
  }

  acceptSemanticComponentInstallationOffer(
    request: AcceptSemanticInstallationOfferRequest,
    signal?: AbortSignal,
  ): Promise<SemanticInstallReceipt> {
    return this.ctx.perform('acceptSemanticComponentInstallationOffer', signal, () => {
      this.ctx.requireSemanticAvailable();
      const offer = this.ctx.semanticOffers.get(request.offerId);
      if (offer === undefined) {
        throw new MockClientError('consentRequired', 'A reviewed installation offer is required');
      }
      this.ctx.semanticOffers.delete(request.offerId);
      this.ctx.semanticStatus = {
        lifecycle: { state: 'installedEnabled' },
        dataRoot: offer.dataRoot,
        activeModel: { profile: offer.profile, identity: offer.resolvedModel },
        migration: null,
        components: mockSemanticInstalledComponents(),
        diskUse: installedSemanticDiskUse(),
      };
      return {
        installedArtifactIds: offer.components.map(({ artifactId }) => artifactId),
      };
    });
  }

  pauseSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('pauseSemanticComponentIndexing', signal, () => {
      this.ctx.requireSemanticLifecycle('installedEnabled');
      this.ctx.semanticStatus = { ...this.ctx.semanticStatus, lifecycle: { state: 'paused' } };
    });
  }

  resumeSemanticComponentIndexing(signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('resumeSemanticComponentIndexing', signal, () => {
      this.ctx.requireSemanticLifecycle('paused');
      this.ctx.semanticStatus = {
        ...this.ctx.semanticStatus,
        lifecycle: { state: 'installedEnabled' },
      };
    });
  }

  createSemanticComponentIndexRemovalPlan(
    request: CreateSemanticIndexRemovalPlanRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalPlan> {
    return this.ctx.perform('createSemanticComponentIndexRemovalPlan', signal, () => {
      this.ctx.requireSemanticAvailable();
      if (!/^[A-Za-z0-9._-]+$/u.test(request.enrolmentId)) {
        throw new MockClientError('invalidEnrolment', 'The enrolment identifier is invalid');
      }
      const expected = this.ctx.semanticEnrolmentInventory.get(request.enrolmentId);
      if (expected === undefined) {
        throw new MockClientError('invalidEnrolment', 'The enrolment identifier is unknown');
      }
      this.ctx.semanticIndexRemovalSequence += 1;
      const plan: SemanticIndexRemovalPlan = {
        planId: `mock-index-removal-${this.ctx.semanticIndexRemovalSequence}`,
        enrolmentId: request.enrolmentId,
        expected: structuredClone(expected),
      };
      this.ctx.semanticIndexRemovalPlans.set(plan.planId, plan);
      return structuredClone(plan);
    });
  }

  confirmSemanticComponentIndexRemoval(
    request: ConfirmSemanticIndexRemovalRequest,
    signal?: AbortSignal,
  ): Promise<SemanticIndexRemovalReceipt> {
    return this.ctx.perform('confirmSemanticComponentIndexRemoval', signal, () => {
      this.ctx.requireSemanticAvailable();
      const plan = this.ctx.semanticIndexRemovalPlans.get(request.planId);
      if (plan === undefined) {
        throw new MockClientError('indexRemoval', 'The index removal plan is stale or unknown');
      }
      this.ctx.semanticIndexRemovalPlans.delete(request.planId);
      const inventory = this.ctx.semanticEnrolmentInventory.get(plan.enrolmentId);
      if (inventory === undefined || !sameSemanticIndexCounts(inventory, plan.expected)) {
        throw new MockClientError('indexRemoval', 'The index removal plan is stale or unknown');
      }
      this.ctx.semanticEnrolmentInventory.delete(plan.enrolmentId);
      for (const [planId, candidate] of this.ctx.semanticIndexRemovalPlans) {
        if (candidate.enrolmentId === plan.enrolmentId) {
          this.ctx.semanticIndexRemovalPlans.delete(planId);
        }
      }
      return {
        enrolmentId: plan.enrolmentId,
        deleted: structuredClone(inventory),
        conversationEvidenceDeleted: true,
      };
    });
  }

  moveSemanticComponentData(
    request: MoveSemanticDataRequest,
    signal?: AbortSignal,
  ): Promise<SemanticDataMoveReceipt> {
    return this.ctx.perform('moveSemanticComponentData', signal, () => {
      this.ctx.requireSemanticAvailable();
      if (request.destination.trim().length === 0) {
        throw new MockClientError('dataMigration', 'A destination is required');
      }
      const source = this.ctx.semanticStatus.dataRoot ?? 'mock/semantic';
      this.ctx.semanticStatus = { ...this.ctx.semanticStatus, dataRoot: request.destination };
      return {
        source,
        destination: request.destination,
        verifiedBytes: this.ctx.semanticStatus.diskUse.totalBytes,
        verifiedFileCount: this.ctx.semanticStatus.components.length,
      };
    });
  }

  uninstallSemanticComponents(
    request: UninstallSemanticComponentsRequest,
    signal?: AbortSignal,
  ): Promise<SemanticUninstallReceipt> {
    return this.ctx.perform('uninstallSemanticComponents', signal, () => {
      this.ctx.requireSemanticAvailable();
      const removedComponentCount = this.ctx.semanticStatus.components.length;
      this.ctx.semanticStatus = {
        ...this.ctx.semanticStatus,
        lifecycle: { state: 'uninstalled', indexDecision: request.indexDecision },
        components: [],
        migration: null,
        ...(request.indexDecision === 'delete'
          ? { activeModel: null, diskUse: emptySemanticDiskUse() }
          : { diskUse: retainedSemanticDiskUse() }),
      };
      return { indexDecision: request.indexDecision, removedComponentCount };
    });
  }

  installSemanticComponentWorkerPatch(
    _request: InstallSemanticWorkerPatchRequest,
    signal?: AbortSignal,
  ): Promise<SemanticWorkerPatchResponse> {
    return this.ctx.perform('installSemanticComponentWorkerPatch', signal, () => {
      this.ctx.requireSemanticAvailable();
      return { receipt: null };
    });
  }

  importSemanticComponentLocalModel(
    request: ImportSemanticLocalModelRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return this.ctx.perform('importSemanticComponentLocalModel', signal, () => {
      this.ctx.requireSemanticAvailable();
      if (
        request.sourcePath.trim().length === 0 ||
        /^[A-Za-z][A-Za-z0-9+.-]*:\/\//u.test(request.sourcePath.trim()) ||
        request.modelId.trim().length === 0 ||
        request.upstreamRevision.trim().length === 0 ||
        request.licenseSpdx.trim().length === 0 ||
        request.licenseNotice.trim().length === 0 ||
        request.tokenizer.trim().length === 0 ||
        request.dimensions <= 0 ||
        request.normalization == null ||
        request.runtimeComponentId.trim().length === 0 ||
        request.runtimeVersionRequirement.trim().length === 0 ||
        request.languageCoverage.length === 0 ||
        request.languageCoverage.some((language) => language.trim().length === 0) ||
        request.estimatedDiskBytes <= 0 ||
        request.estimatedRamBytes <= 0
      ) {
        throw new MockClientError(
          'invalidLocalModelMetadata',
          'Complete local model metadata is required',
        );
      }
      return this.ctx.createSemanticMigrationPlan(
        request.profile,
        {
          modelId: request.modelId,
          revision: request.upstreamRevision,
        },
        request.estimate,
      );
    });
  }

  planSemanticComponentModelMigration(
    request: PlanSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationPlan> {
    return this.ctx.perform('planSemanticComponentModelMigration', signal, () => {
      this.ctx.requireSemanticAvailable();
      return this.ctx.createSemanticMigrationPlan(
        request.profile,
        mockSemanticIdentity(request.profile),
        request.estimate,
      );
    });
  }

  confirmSemanticComponentModelMigration(
    request: ConfirmSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return this.ctx.perform('confirmSemanticComponentModelMigration', signal, () => {
      this.ctx.requireSemanticAvailable();
      const plan = this.ctx.semanticMigrationPlan(request.migrationId);
      const progress = mockSemanticMigrationProgress(
        plan.migrationId,
        0,
        plan.estimate,
        plan.target,
        null,
      );
      this.ctx.semanticStatus = {
        ...this.ctx.semanticStatus,
        lifecycle: { state: 'migrating', progress },
        migration: progress,
      };
      return structuredClone(progress);
    });
  }

  checkpointSemanticComponentModelMigration(
    request: CheckpointSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelMigrationProgress> {
    return this.ctx.perform('checkpointSemanticComponentModelMigration', signal, () => {
      this.ctx.requireSemanticAvailable();
      const plan = this.ctx.semanticMigrationPlan(request.migrationId);
      const previous = this.ctx.semanticStatus.migration;
      if (
        previous == null ||
        previous.migrationId !== request.migrationId ||
        request.completedDocuments < previous.completedDocuments ||
        request.completedDocuments > plan.estimate.documents
      ) {
        throw new MockClientError('invalidMigrationProgress', 'Migration progress is invalid');
      }
      const progress = mockSemanticMigrationProgress(
        plan.migrationId,
        request.completedDocuments,
        plan.estimate,
        plan.target,
        request.resumeCursor ?? null,
      );
      this.ctx.semanticStatus = {
        ...this.ctx.semanticStatus,
        lifecycle: { state: 'migrating', progress },
        migration: progress,
      };
      return structuredClone(progress);
    });
  }

  completeSemanticComponentModelMigration(
    request: CompleteSemanticModelMigrationRequest,
    signal?: AbortSignal,
  ): Promise<SemanticModelSelection> {
    return this.ctx.perform('completeSemanticComponentModelMigration', signal, () => {
      this.ctx.requireSemanticAvailable();
      const plan = this.ctx.semanticMigrationPlan(request.migrationId);
      if (
        this.ctx.semanticStatus.migration?.migrationId !== request.migrationId ||
        this.ctx.semanticStatus.migration.completedDocuments < plan.estimate.documents
      ) {
        throw new MockClientError('invalidMigrationProgress', 'Migration is not complete');
      }
      this.ctx.semanticMigrationPlans.delete(request.migrationId);
      this.ctx.semanticStatus = {
        ...this.ctx.semanticStatus,
        lifecycle: { state: 'installedEnabled' },
        activeModel: plan.target,
        migration: null,
      };
      return structuredClone(plan.target);
    });
  }

  getSemanticLibraryCapabilities(signal?: AbortSignal): Promise<SemanticLibraryCapabilities> {
    return this.ctx.perform('getSemanticLibraryCapabilities', signal, () => ({
      authority: 'deterministicMock',
      operations: [
        'viewStatus',
        'viewFolderStatus',
        'previewEnrolment',
        'enrol',
        'planExclusion',
        'confirmExclusion',
        'resumeCleanup',
        'pause',
        'resume',
        'updateEligibilityOverrides',
        'updateRootWorkspaces',
        ...(this.ctx.semanticLibrary.gemmaMedia ? (['updateGemmaMedia'] as const) : []),
      ],
    }));
  }

  getSemanticLibraryStatus(signal?: AbortSignal): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('getSemanticLibraryStatus', signal, () =>
      structuredClone(this.ctx.semanticLibrary),
    );
  }

  rescanSemanticRoot(rootId: string, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('rescanSemanticRoot', signal, () => {
      if (!this.ctx.semanticLibrary.roots.some((root) => root.id === rootId)) {
        throw new MockClientError('notFound', 'Semantic root not found');
      }
    });
  }

  updateGemmaMedia(
    request: UpdateGemmaMediaRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('updateGemmaMedia', signal, () => {
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      const previous = this.ctx.semanticLibrary.gemmaMedia;
      if (!previous) throw new MockClientError('unavailable', 'A Gemma library is required');
      if (
        !request.confirmRemoval &&
        ((previous.images && !request.images) ||
          (previous.audio && !request.audio) ||
          (previous.video && !request.video))
      ) {
        throw new MockClientError('staleConfirmation', 'Removing media requires confirmation');
      }
      this.ctx.semanticLibrary.gemmaMedia = {
        images: request.images,
        audio: request.audio,
        video: request.video,
      };
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  listSemanticVocabularies(signal?: AbortSignal): Promise<readonly SemanticVocabulary[]> {
    return this.ctx.perform('listSemanticVocabularies', signal, () =>
      structuredClone(this.ctx.semanticVocabularies),
    );
  }

  inspectSemanticVocabulary(_document: string, signal?: AbortSignal): Promise<SkosDocument> {
    return this.ctx.perform('inspectSemanticVocabulary', signal, () => ({
      schemes: [],
      unknownPredicates: [],
    }));
  }

  importSemanticVocabulary(
    document: string,
    _scheme?: string,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    return this.ctx.perform('importSemanticVocabulary', signal, () => {
      const vocabulary = mockVocabulary(document);
      if (this.ctx.semanticVocabularies.some(({ id }) => id === vocabulary.id)) {
        throw new MockClientError('invalidRequest', 'Vocabulary already exists');
      }
      this.ctx.semanticVocabularies.push(vocabulary);
      return structuredClone(vocabulary);
    });
  }

  exportSemanticVocabulary(vocabularyId: string, signal?: AbortSignal): Promise<string> {
    return this.ctx.perform('exportSemanticVocabulary', signal, () => {
      const vocabulary = this.ctx.semanticVocabularies.find(({ id }) => id === vocabularyId);
      if (!vocabulary) throw new MockClientError('notFound', 'Vocabulary not found');
      return JSON.stringify({
        format: 'procyon-skos-1',
        id: vocabulary.id,
        name: vocabulary.name,
        concepts: vocabulary.concepts,
        extensions: vocabulary.extensions,
        labellingConfig: labellingConfigOrDefault(vocabulary.labellingConfig),
      });
    });
  }

  updateSemanticVocabularyLabelling(
    request: UpdateSemanticVocabularyLabellingRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    return this.ctx.perform('updateSemanticVocabularyLabelling', signal, () => {
      const source = mockRecord(request, 'updateSemanticVocabularyLabellingRequest');
      const vocabularyId = mockVocabularyId(source.vocabularyId);
      const labellingConfig = mockUpdateConfig(source.labellingConfig);
      const index = this.ctx.semanticVocabularies.findIndex(({ id }) => id === vocabularyId);
      const current = this.ctx.semanticVocabularies[index];
      if (!current) throw new MockClientError('invalidRequest', 'Vocabulary not found');
      const updated: SemanticVocabulary = {
        ...current,
        labellingConfig,
        revision: current.revision + 1,
      };
      this.ctx.semanticVocabularies[index] = updated;
      return structuredClone(updated);
    });
  }

  attachSemanticVocabulary(
    request: AttachSemanticVocabularyRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    return this.ctx.perform('attachSemanticVocabulary', signal, () => {
      const index = this.ctx.semanticVocabularies.findIndex(
        ({ id }) => id === request.vocabularyId,
      );
      const current = this.ctx.semanticVocabularies[index];
      if (!current) throw new MockClientError('notFound', 'Vocabulary not found');
      const updated: SemanticVocabulary = {
        ...current,
        workspaceIds: request.workspaceId
          ? [...new Set([...current.workspaceIds, request.workspaceId])]
          : current.workspaceIds,
        rootIds: request.rootId
          ? [...new Set([...current.rootIds, request.rootId])]
          : current.rootIds,
        revision: current.revision + 1,
      };
      this.ctx.semanticVocabularies[index] = updated;
      return structuredClone(updated);
    });
  }

  reviewSemanticConceptCandidate(
    request: ReviewConceptCandidateRequest,
    signal?: AbortSignal,
  ): Promise<SemanticVocabulary> {
    return this.ctx.perform('reviewSemanticConceptCandidate', signal, () => {
      const index = this.ctx.semanticVocabularies.findIndex(
        ({ id }) => id === request.vocabularyId,
      );
      const current = this.ctx.semanticVocabularies[index];
      if (!current) throw new MockClientError('notFound', 'Vocabulary not found');
      const updated: SemanticVocabulary = {
        ...current,
        reviewQueue: current.reviewQueue.map((candidate) =>
          candidate.id === request.candidateId
            ? { ...candidate, status: request.action === 'reject' ? 'rejected' : 'accepted' }
            : candidate,
        ),
        revision: current.revision + 1,
      };
      this.ctx.semanticVocabularies[index] = updated;
      return structuredClone(updated);
    });
  }

  deleteSemanticVocabulary(
    vocabularyId: string,
    confirmAffected: boolean,
    signal?: AbortSignal,
  ): Promise<DeleteSemanticVocabularyImpact> {
    return this.ctx.perform('deleteSemanticVocabulary', signal, () => {
      const vocabulary = this.ctx.semanticVocabularies.find(({ id }) => id === vocabularyId);
      if (!vocabulary) throw new MockClientError('notFound', 'Vocabulary not found');
      const requiresConfirmation =
        vocabulary.workspaceIds.length > 0 || vocabulary.rootIds.length > 0;
      const deleted = confirmAffected || !requiresConfirmation;
      if (deleted) {
        this.ctx.semanticVocabularies = this.ctx.semanticVocabularies.filter(
          ({ id }) => id !== vocabularyId,
        );
      }
      return {
        vocabularyId,
        affectedWorkspaceIds: vocabulary.workspaceIds,
        affectedRootIds: vocabulary.rootIds,
        requiresConfirmation,
        deleted,
      };
    });
  }

  getSemanticFolderStatus(
    request: GetSemanticFolderStatusRequest,
    signal?: AbortSignal,
  ): Promise<SemanticFolderStatus> {
    return this.ctx.perform('getSemanticFolderStatus', signal, () => {
      this.ctx.requireActiveSemanticFolder(request.workspaceId, request.location);
      const matchingExclusions = this.ctx.semanticLibrary.roots
        .flatMap((root) =>
          root.exclusions
            .filter((exclusion) => semanticLocationContains(exclusion.location, request.location))
            .map((exclusion) => ({ root, exclusion })),
        )
        .sort(
          (left, right) => left.exclusion.location.uri.length - right.exclusion.location.uri.length,
        );
      const excluded = matchingExclusions.at(-1);
      if (excluded !== undefined) {
        return {
          consent: 'excluded',
          rootId: excluded.root.id,
          exclusionId: excluded.exclusion.id,
          workspaceReferenced:
            excluded.root.workspaceReferences.length === 0 ||
            excluded.root.workspaceReferences.includes(request.workspaceId),
          sourceAvailable: excluded.root.availability.state === 'available',
          unavailableReason:
            excluded.root.availability.state === 'temporarilyUnavailable'
              ? excluded.root.availability.reason
              : null,
        };
      }
      const matchingRoots = this.ctx.semanticLibrary.roots
        .filter(
          (root) =>
            root.location.providerId === request.location.providerId &&
            (root.location.uri === request.location.uri ||
              (root.recursive && semanticLocationContains(root.location, request.location))),
        )
        .sort((left, right) => left.location.uri.length - right.location.uri.length);
      const root = matchingRoots.at(-1);
      if (root === undefined) {
        return {
          consent: 'notIncluded',
          rootId: null,
          exclusionId: null,
          workspaceReferenced: false,
          sourceAvailable: true,
          unavailableReason: null,
        };
      }
      return {
        consent:
          root.location.uri === request.location.uri ? 'includedHere' : 'inheritedFromParent',
        rootId: root.id,
        exclusionId: null,
        workspaceReferenced:
          root.workspaceReferences.length === 0 ||
          root.workspaceReferences.includes(request.workspaceId),
        sourceAvailable: root.availability.state === 'available',
        unavailableReason:
          root.availability.state === 'temporarilyUnavailable' ? root.availability.reason : null,
      };
    });
  }

  inspectSemanticJsonlFile(
    request: InspectSemanticJsonlRequest,
    signal?: AbortSignal,
  ): Promise<SemanticJsonlInspection> {
    return this.ctx.perform('inspectSemanticJsonlFile', signal, () => {
      this.ctx.requireActiveSemanticFile(request.workspaceId, request.location);
      return structuredClone(MOCK_JSONL_INSPECTION);
    });
  }

  previewSemanticEnrolment(
    request: PreviewSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticEnrolmentPreview> {
    return this.ctx.perform('previewSemanticEnrolment', signal, () => {
      if (request.jsonlMapping == null) {
        this.ctx.requireActiveSemanticFolder(request.workspaceId, request.location);
      } else {
        this.ctx.requireActiveSemanticFile(request.workspaceId, request.location);
      }
      this.ctx.semanticLibrarySequence += 1;
      const confirmationId = `mock-enrol-confirmation-${this.ctx.semanticLibrarySequence}`;
      this.ctx.semanticEnrolmentPreviews.set(confirmationId, {
        ...structuredClone(request),
        policyRevision: this.ctx.semanticLibrary.revision,
      });
      return {
        confirmationId,
        policyRevision: this.ctx.semanticLibrary.revision,
        location: structuredClone(request.location),
        recursive: request.recursive,
        pdfImagesEnabled: request.pdfImagesEnabled ?? false,
        pdfImagePageBudget: request.pdfImagePageBudget ?? null,
        jsonlMapping: request.jsonlMapping ?? null,
        normalizedExcerptsRetainedLocally: true,
        estimate: {
          completeness: 'partial',
          estimatedFiles: 42,
          estimatedSourceBytes: 4_200,
          estimatedExtractedBytes: 1_200,
          estimatedVectorBytes: 800,
          estimatedAdditionalLocalBytes: 2_500,
          missingModelDownloadBytes: 500,
          skippedReasonCounts: [
            { reason: 'hidden', count: 1 },
            { reason: 'unsupportedMime', count: 1 },
          ],
          exceededBudgets: [],
          unavailableReason: null,
        },
      };
    });
  }

  confirmSemanticEnrolment(
    request: ConfirmSemanticEnrolmentRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('confirmSemanticEnrolment', signal, () => {
      try {
        this.ctx.requireActiveSemanticFolder(request.workspaceId, request.location);
      } catch {
        this.ctx.requireActiveSemanticFile(request.workspaceId, request.location);
      }
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      const preview = this.ctx.semanticEnrolmentPreviews.get(request.confirmationId);
      if (
        preview === undefined ||
        preview.policyRevision !== request.policyRevision ||
        preview.workspaceId !== request.workspaceId ||
        preview.location.providerId !== request.location.providerId ||
        preview.location.uri !== request.location.uri
      ) {
        throw new MockClientError(
          'staleConfirmation',
          'Semantic library confirmation is stale or invalid',
        );
      }
      this.ctx.semanticEnrolmentPreviews.delete(request.confirmationId);
      const existing = this.ctx.semanticLibrary.roots.find(
        (root) =>
          root.location.providerId === request.location.providerId &&
          root.location.uri === request.location.uri,
      );
      if (existing === undefined) {
        this.ctx.semanticLibrarySequence += 1;
        this.ctx.semanticLibrary.roots.push({
          id: `00000000-0000-0000-0000-${String(this.ctx.semanticLibrarySequence).padStart(12, '0')}`,
          location: structuredClone(request.location),
          recursive: preview.recursive,
          pdfImagesEnabled: preview.pdfImagesEnabled ?? false,
          pdfImagePageBudget: preview.pdfImagePageBudget ?? null,
          jsonlMapping: preview.jsonlMapping ?? null,
          stableIdentityVerified: true,
          workspaceReferences: [request.workspaceId],
          eligibilityOverrides: [],
          attachedVocabularyIds: [],
          eligibilityReasonCounts: [
            { reason: 'hidden', count: 1 },
            { reason: 'unsupportedMime', count: 1 },
          ],
          ocrRequiredFiles: [],
          skippedFiles: [],
          availability: { state: 'available' },
          reconciliationGeneration: 0,
          indexedGeneration: 0,
          exclusions: [],
        });
      } else {
        existing.pdfImagesEnabled = preview.pdfImagesEnabled ?? false;
        existing.pdfImagePageBudget = preview.pdfImagePageBudget ?? null;
        existing.jsonlMapping = preview.jsonlMapping ?? null;
        if (
          existing.workspaceReferences.length > 0 &&
          !existing.workspaceReferences.includes(request.workspaceId)
        ) {
          existing.workspaceReferences.push(request.workspaceId);
        }
      }
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  planSemanticExclusion(
    request: PlanSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticExclusionPlan> {
    return this.ctx.perform('planSemanticExclusion', signal, () => {
      this.ctx.requireActiveOrEnrolledSemanticRoot(request.workspaceId, request.location);
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      const root = this.ctx.semanticRootFor(request.location);
      if (root === undefined) {
        throw new MockClientError('notEnrolled', 'The folder is not included');
      }
      this.ctx.semanticLibrarySequence += 1;
      const confirmationId = `mock-exclusion-confirmation-${this.ctx.semanticLibrarySequence}`;
      this.ctx.semanticExclusionPlans.set(confirmationId, {
        ...structuredClone(request),
        rootId: root.id,
      });
      return {
        confirmationId,
        policyRevision: request.policyRevision,
        rootId: root.id,
        location: structuredClone(request.location),
        categories: mockCleanupCategories(false),
      };
    });
  }

  confirmSemanticExclusion(
    request: ConfirmSemanticExclusionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('confirmSemanticExclusion', signal, () => {
      this.ctx.requireActiveOrEnrolledSemanticRoot(request.workspaceId, request.location);
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      const plan = this.ctx.semanticExclusionPlans.get(request.confirmationId);
      if (
        plan === undefined ||
        plan.policyRevision !== request.policyRevision ||
        plan.workspaceId !== request.workspaceId ||
        plan.location.providerId !== request.location.providerId ||
        plan.location.uri !== request.location.uri
      ) {
        throw new MockClientError(
          'staleConfirmation',
          'Semantic library confirmation is stale or invalid',
        );
      }
      const root = this.ctx.semanticLibrary.roots.find((candidate) => candidate.id === plan.rootId);
      if (root === undefined) throw new MockClientError('notFound', 'Semantic root not found');
      this.ctx.semanticLibrarySequence += 1;
      root.exclusions.push({
        id: `00000000-0000-0000-0001-${String(this.ctx.semanticLibrarySequence).padStart(12, '0')}`,
        location: structuredClone(request.location),
        cleanup: {
          planId: `00000000-0000-0000-0002-${String(this.ctx.semanticLibrarySequence).padStart(12, '0')}`,
          status: 'complete',
          categories: mockCleanupCategories(true),
        },
      });
      this.ctx.semanticExclusionPlans.delete(request.confirmationId);
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  resumeSemanticCleanup(
    request: ResumeSemanticCleanupRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('resumeSemanticCleanup', signal, () => {
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      const cleanup = this.ctx.semanticLibrary.roots
        .flatMap((root) => root.exclusions)
        .map((exclusion) => exclusion.cleanup)
        .find((candidate) => candidate.planId === request.planId);
      if (cleanup === undefined) throw new MockClientError('notFound', 'Cleanup plan not found');
      cleanup.status = 'complete';
      cleanup.categories = mockCleanupCategories(true);
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  pauseSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('pauseSemanticLibrary', signal, () => {
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      this.ctx.semanticLibrary.paused = true;
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  resumeSemanticLibrary(
    request: SemanticLibraryRevisionRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('resumeSemanticLibrary', signal, () => {
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      this.ctx.semanticLibrary.paused = false;
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  updateSemanticEligibilityOverrides(
    request: UpdateSemanticEligibilityOverridesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('updateSemanticEligibilityOverrides', signal, () => {
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      const root = this.ctx.semanticLibrary.roots.find(
        (candidate) => candidate.id === request.rootId,
      );
      if (root === undefined) throw new MockClientError('notFound', 'Semantic root not found');
      if (
        root.workspaceReferences.length > 0 &&
        !root.workspaceReferences.includes(request.workspaceId)
      ) {
        throw new MockClientError('workspaceRequired', 'An active workspace/root is required');
      }
      const safeReasons = new Set([
        'hidden',
        'system',
        'applicationOrPackageBundle',
        'dependencyDirectory',
        'buildDirectory',
        'cacheDirectory',
        'gitIgnored',
      ]);
      if (
        request.overrides.some(
          (override) => override.action === 'include' && !safeReasons.has(override.reason),
        )
      ) {
        throw new MockClientError(
          'unsafeEligibilityOverride',
          'This eligibility reason cannot be overridden',
        );
      }
      root.eligibilityOverrides = structuredClone(request.overrides);
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  updateSemanticRootWorkspaces(
    request: UpdateSemanticRootWorkspacesRequest,
    signal?: AbortSignal,
  ): Promise<SemanticLibraryStatus> {
    return this.ctx.perform('updateSemanticRootWorkspaces', signal, () => {
      this.ctx.requireSemanticLibraryRevision(request.policyRevision);
      const root = this.ctx.semanticLibrary.roots.find(
        (candidate) => candidate.id === request.rootId,
      );
      if (root === undefined) throw new MockClientError('notFound', 'Semantic root not found');
      root.workspaceReferences = [...new Set(request.workspaceIds)];
      this.ctx.advanceSemanticLibraryRevision();
      return structuredClone(this.ctx.semanticLibrary);
    });
  }

  getLlmDiscoveryStatus(signal?: AbortSignal): Promise<LlmDiscoveryStatus> {
    return this.ctx.perform('getLlmDiscoveryStatus', signal, () => ({
      loopbackAvailable: true,
      firstRunPending: this.ctx.llmProfiles.size === 0 && this.ctx.llmDiscovery === 'pending',
      showBanner: this.ctx.llmProfiles.size === 0 && this.ctx.llmDiscovery === 'skipped',
    }));
  }

  detectLocalLlmServers(signal?: AbortSignal): Promise<DetectedLlmServer[]> {
    return this.ctx.perform('detectLocalLlmServers', signal, () =>
      structuredClone([...this.ctx.detectedLlmServers]),
    );
  }

  chooseLlmDiscovery(choice: LlmDiscoveryChoice, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('chooseLlmDiscovery', signal, () => {
      if (choice.kind === 'use') {
        const server = this.ctx.detectedLlmServers.find(({ preset }) => preset === choice.preset);
        if (server === undefined || !server.models.includes(choice.model)) {
          throw new MockClientError('invalidRequest', 'Unknown local server or model');
        }
        const saved =
          [...this.ctx.llmProfiles.values()].find(
            (profile) =>
              profile.preset === server.preset &&
              profile.baseUrl === server.baseUrl &&
              profile.model === choice.model &&
              !profile.hasCredential &&
              profile.capabilities.includes('chatCompletions'),
          ) ??
          this.addLlmProfile({
            ...llmPresetDefaults,
            name: server.name,
            preset: server.preset,
            baseUrl: server.baseUrl,
            model: choice.model,
            redactFilenames: false,
          });
        const assignment = { profileId: saved.id, model: choice.model, allowCloud: false };
        this.ctx.llmRoles = {
          ...this.ctx.llmRoles,
          chat: { ...assignment, thinking: this.ctx.llmRoles.chat?.thinking ?? 'auto' },
          embeddings: { ...assignment, thinking: this.ctx.llmRoles.embeddings?.thinking ?? 'auto' },
        };
      }
      this.ctx.llmDiscovery =
        choice.kind === 'later' ? 'skipped' : choice.kind === 'reset' ? 'pending' : 'complete';
    });
  }

  listLlmProfilePresets(signal?: AbortSignal): Promise<LlmProfilePreset[]> {
    return this.ctx.perform('listLlmProfilePresets', signal, () => {
      return [
        {
          ...llmPresetDefaults,
          name: 'Ollama',
          preset: 'ollama',
          baseUrl: 'http://127.0.0.1:11434',
          redactFilenames: false,
        },
        {
          ...llmPresetDefaults,
          name: 'LM Studio',
          preset: 'lmStudio',
          baseUrl: 'http://127.0.0.1:1234',
          redactFilenames: false,
        },
        {
          ...llmPresetDefaults,
          name: 'vLLM',
          preset: 'vllm',
          baseUrl: 'http://127.0.0.1:8000',
          redactFilenames: false,
        },
        {
          ...llmPresetDefaults,
          name: 'SGLang',
          preset: 'sglang',
          baseUrl: 'http://127.0.0.1:30000',
          redactFilenames: false,
        },
        {
          ...llmPresetDefaults,
          name: 'OMLX',
          preset: 'omlx',
          baseUrl: 'http://127.0.0.1:8000',
          redactFilenames: false,
        },
        {
          ...llmPresetDefaults,
          name: 'mlx-serve',
          preset: 'mlxServe',
          baseUrl: 'http://127.0.0.1:11234',
          redactFilenames: false,
        },
        {
          ...llmPresetDefaults,
          name: 'OpenAI-compatible',
          preset: 'openAiCompatible',
          baseUrl: 'https://api.openai.com',
          redactFilenames: true,
        },
        {
          ...llmPresetDefaults,
          name: 'Azure OpenAI',
          preset: 'azureOpenAi',
          baseUrl: 'https://example.openai.azure.com',
          apiVersion: '2024-10-21',
          redactFilenames: true,
        },
        {
          ...llmPresetDefaults,
          name: 'Alibaba Cloud Model Studio',
          preset: 'modelStudio',
          baseUrl: 'https://dashscope.aliyuncs.com/api/v1',
          // qwen-image and the wan* models answer the async task API and no chat here.
          capabilities: ['dashscopeTasks'],
          redactFilenames: true,
        },
        {
          ...llmPresetDefaults,
          name: 'Qwen Image (Alibaba Cloud)',
          preset: 'qwenImage',
          baseUrl: 'https://dashscope.aliyuncs.com/api/v1',
          model: 'qwen-image',
          capabilities: ['dashscopeTasks'],
          redactFilenames: true,
        },
      ];
    });
  }

  streamFileAssistantReply(
    request: FileAssistantRequest,
    onEvent: (event: FileAssistantEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('streamFileAssistantReply', signal, () => {
      const profile = this.ctx.llmProfiles.get(request.profileId);
      if (profile?.locality === 'cloud' && profile.consentedHost == null) {
        onEvent({ type: 'failed', reason: 'consentRequired' });
        return;
      }
      const prompt = request.messages.at(-1)?.content ?? '';
      const text = `# ${request.fileName}\n\n${prompt}\n`;
      for (const fragment of text.match(/[\s\S]{1,12}/gu) ?? []) {
        onEvent({ type: 'delta', text: fragment });
      }
      onEvent({ type: 'done', text });
    });
  }

  cancelFileAssistantReply(_requestId: string): Promise<void> {
    return Promise.resolve();
  }

  listChatConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversationSummary[]> {
    return this.ctx.perform('listChatConversations', signal, () =>
      [...this.ctx.chatConversations.values()]
        .filter((record) => record.workspaceId === workspaceId)
        .map(({ conversation }) => summaryOf(conversation))
        .sort((left, right) => right.updatedAt.localeCompare(left.updatedAt)),
    );
  }

  createChatConversation(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return this.ctx.perform('createChatConversation', signal, () => {
      const conversation: ChatConversation = {
        id: crypto.randomUUID(),
        title: '',
        updatedAt: new Date().toISOString(),
        messages: [],
      };
      this.ctx.chatConversations.set(conversation.id, { workspaceId, conversation });
      return structuredClone(conversation);
    });
  }

  getChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return this.ctx.perform('getChatConversation', signal, () =>
      structuredClone(
        chatRecord(this.ctx.chatConversations, workspaceId, conversationId).conversation,
      ),
    );
  }

  renameChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    title: string,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return this.ctx.perform('renameChatConversation', signal, () => {
      const { conversation } = chatRecord(this.ctx.chatConversations, workspaceId, conversationId);
      conversation.title = title.trim();
      return structuredClone(conversation);
    });
  }

  rewindChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return this.ctx.perform('rewindChatConversation', signal, () => {
      const record = chatRecord(this.ctx.chatConversations, workspaceId, conversationId);
      const { conversation } = record;
      if (!Number.isInteger(keep) || keep < 0 || keep > conversation.messages.length) {
        throw new MockClientError('invalidRequest', 'The rewind point is past the end');
      }
      conversation.messages = conversation.messages.slice(0, keep);
      conversation.updatedAt = new Date().toISOString();
      return structuredClone(conversation);
    });
  }

  listAgentCheckpoints(_key: string, signal?: AbortSignal): Promise<readonly AgentCheckpoint[]> {
    return this.ctx.perform('listAgentCheckpoints', signal, () => []);
  }

  getAgentFriction(signal?: AbortSignal): Promise<AgentFrictionReport> {
    return this.ctx.perform('getAgentFriction', signal, () => ({
      windowDays: 30,
      collecting: true,
      totalCalls: 0,
      tools: [],
      turnEnds: [],
    }));
  }

  listAgentLessons(signal?: AbortSignal): Promise<AgentLessons> {
    return this.ctx.perform('listAgentLessons', signal, () => ({
      enabled: this.ctx.settings.agentLessons,
      notesConfigured: true,
      lessons: structuredClone(this.lessons),
    }));
  }

  rememberAgentLesson(
    request: RememberAgentLessonRequest,
    signal?: AbortSignal,
  ): Promise<AgentLesson> {
    return this.ctx.perform('rememberAgentLesson', signal, () => {
      const words = request.words.trim();
      if (!this.ctx.settings.agentLessons || words === '') {
        throw new Error('Learning lessons is off, or there are no words.');
      }
      const lesson: AgentLesson = {
        id: `lesson-${this.lessons.length + 1}`,
        path: `lessons/lesson-${this.lessons.length + 1}.md`,
        when: 'the person asked to remember this',
        do: words,
        ...(request.tool ? { tool: request.tool } : {}),
        status: 'active',
        source: 'person',
        created: new Date().toISOString().slice(0, 10),
        uses: 0,
        successes: 0,
      };
      this.lessons.unshift(lesson);
      return structuredClone(lesson);
    });
  }

  setAgentLessonStatus(
    id: string,
    status: AgentLessonStatus,
    signal?: AbortSignal,
  ): Promise<AgentLesson> {
    return this.ctx.perform('setAgentLessonStatus', signal, () => {
      const lesson = this.lessons.find((item) => item.id === id);
      if (!lesson) {
        throw new Error(`There is no lesson ${id}.`);
      }
      lesson.status = status;
      return structuredClone(lesson);
    });
  }

  deleteAgentLesson(id: string, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('deleteAgentLesson', signal, () => {
      const index = this.lessons.findIndex((item) => item.id === id);
      if (index < 0) {
        throw new Error(`There is no lesson ${id}.`);
      }
      this.lessons.splice(index, 1);
    });
  }

  rewindAgentFiles(
    _request: RewindAgentFilesRequest,
    signal?: AbortSignal,
  ): Promise<AgentRewindReport> {
    return this.ctx.perform('rewindAgentFiles', signal, () => ({
      restored: [],
      removed: [],
      conflicts: [],
      failed: [],
      complete: true,
    }));
  }

  chatFiles(_folder: string, signal?: AbortSignal): Promise<ChatFiles> {
    return this.ctx.perform('chatFiles', signal, () => ({ files: [], truncated: false }));
  }

  chatSkills(_folder: string | undefined, signal?: AbortSignal): Promise<readonly ChatSkill[]> {
    return this.ctx.perform('chatSkills', signal, () => []);
  }

  forkChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    keep: number,
    signal?: AbortSignal,
  ): Promise<ChatConversation> {
    return this.ctx.perform('forkChatConversation', signal, () => {
      const { conversation } = chatRecord(this.ctx.chatConversations, workspaceId, conversationId);
      if (!Number.isInteger(keep) || keep < 0 || keep > conversation.messages.length) {
        throw new MockClientError('invalidRequest', 'The fork point is past the end');
      }
      const fork: ChatConversation = {
        id: crypto.randomUUID(),
        title: conversation.title,
        updatedAt: new Date().toISOString(),
        messages: structuredClone(conversation.messages.slice(0, keep)),
        ...(conversation.thinking == null ? {} : { thinking: conversation.thinking }),
      };
      this.ctx.chatConversations.set(fork.id, { workspaceId, conversation: fork });
      return structuredClone(fork);
    });
  }

  deleteChatConversation(
    workspaceId: WorkspaceId,
    conversationId: string,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('deleteChatConversation', signal, () => {
      chatRecord(this.ctx.chatConversations, workspaceId, conversationId);
      this.ctx.chatConversations.delete(conversationId);
    });
  }

  streamChatReply(
    request: ChatReplyRequest,
    onEvent: (event: ChatReplyEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('streamChatReply', signal, () => {
      const record = this.ctx.chatConversations.get(request.conversationId);
      if (record === undefined || record.workspaceId !== request.workspaceId) {
        onEvent({ type: 'failed', reason: 'notFound' });
        return;
      }
      const { conversation } = record;
      conversation.messages.push({
        role: 'user',
        content: request.content,
        context: request.context ?? null,
      });
      if (conversation.title === '') conversation.title = request.content.slice(0, 60);
      // As the backend, the effort is kept with the conversation (task 0361).
      if (request.thinking == null) delete conversation.thinking;
      else conversation.thinking = request.thinking;
      // The mock follows the same consent rule as the backend: a cloud chat endpoint needs consent.
      const assignment = this.ctx.llmRoles.chat;
      const profile =
        assignment == null ? undefined : this.ctx.llmProfiles.get(assignment.profileId);
      if (assignment == null || profile === undefined) {
        onEvent({ type: 'failed', reason: 'roleNotAssigned' });
        return;
      }
      if (profile.locality === 'cloud' && profile.consentedHost == null) {
        onEvent({ type: 'failed', reason: 'consentRequired' });
        return;
      }
      // With a folder the mock behaves like the backend's read-only tools: one lookup step.
      if (request.toolsFolder != null) {
        onEvent({ type: 'step', text: 'Listed .' });
      }
      const text = `Mock reply to: ${request.content}`;
      for (const fragment of text.match(/[\s\S]{1,12}/gu) ?? []) {
        onEvent({ type: 'delta', text: fragment });
      }
      conversation.messages.push({ role: 'assistant', content: text, context: null });
      conversation.updatedAt = new Date().toISOString();
      onEvent({ type: 'done', text });
    });
  }

  cancelChatReply(_requestId: string): Promise<void> {
    return Promise.resolve();
  }

  decideFileApproval(_answer: FileApprovalAnswer): Promise<boolean> {
    return Promise.resolve(false);
  }

  mcpServerStatus(): Promise<McpServerStatus[]> {
    return Promise.resolve([]);
  }

  discardMcpSecret(_secret: string): Promise<boolean> {
    return Promise.resolve(true);
  }

  storeMcpSecret(_label: string, _value: string): Promise<string> {
    return Promise.resolve(crypto.randomUUID());
  }

  listImagePrompts(signal?: AbortSignal): Promise<ImagePrompt[]> {
    return this.ctx.perform('listImagePrompts', signal, () => {
      // Newest first, with the order they were saved breaking a tie: two prompts saved in the same
      // millisecond are still newer and older than each other, and a sort that leaves that to the
      // clock makes the pane's order depend on how fast the machine is.
      const held = [...this.ctx.imagePrompts.values()].map((prompt, index) => ({ prompt, index }));
      held.sort((left, right) => {
        const byTime = right.prompt.updatedAt.localeCompare(left.prompt.updatedAt);
        return byTime !== 0 ? byTime : right.index - left.index;
      });
      return held.map((entry) => entry.prompt);
    });
  }

  saveImagePrompt(prompt: ImagePrompt, signal?: AbortSignal): Promise<ImagePrompt> {
    return this.ctx.perform('saveImagePrompt', signal, () => {
      const subject = prompt.subject.trim();
      if (subject === '') throw new MockClientError('invalidRequest', 'The subject is empty.');
      const next: ImagePrompt = {
        ...prompt,
        subject,
        title: prompt.title?.trim() || mockPromptTitle(subject),
        updatedAt: new Date().toISOString(),
      };
      // The backend folds a prompt identical in everything but identity into the earlier entry.
      const same = [...this.ctx.imagePrompts.values()].find(
        (stored) => stored.id === next.id || sameMockPromptContent(stored, next),
      );
      const stored = same === undefined ? next : { ...next, id: same.id };
      this.ctx.imagePrompts.set(stored.id, stored);
      return stored;
    });
  }

  deleteImagePrompt(promptId: string, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('deleteImagePrompt', signal, () => {
      if (!this.ctx.imagePrompts.delete(promptId)) {
        throw new MockClientError('notFound', 'No such prompt.');
      }
    });
  }

  async generateImages(request: GenerateImagesRequest, signal?: AbortSignal): Promise<ImageBatch> {
    // The mock counts steps the way a reporting endpoint does, so the pane's progress bar has
    // something to move on in the host that runs without a model at all.
    this.imageProgress.set(request.requestId, {
      startedAt: Date.now(),
      total: request.steps ?? MOCK_IMAGE_STEPS,
    });
    try {
      return await this.generateImagesThroughRole(request, signal);
    } finally {
      this.imageProgress.delete(request.requestId);
    }
  }

  /** How far a running generation has got, counted from when the mock started drawing it. */
  imageGenerationProgress(
    requestId: string,
    _signal?: AbortSignal,
  ): Promise<ImageGenerationProgress | undefined> {
    const running = this.imageProgress.get(requestId);
    if (running === undefined) return Promise.resolve(undefined);
    const drawn = Math.floor((Date.now() - running.startedAt) / MOCK_IMAGE_STEP_MS);
    return Promise.resolve({
      stage: drawn === 0 ? 'Preparing' : 'Generating',
      step: Math.min(running.total, drawn),
      total: running.total,
    });
  }

  private async generateImagesThroughRole(
    request: GenerateImagesRequest,
    signal?: AbortSignal,
  ): Promise<ImageBatch> {
    const batch = await this.ctx.perform('generateImages', signal, () => {
      const problem = mockImageRequestProblem(request);
      if (problem !== undefined) {
        throw new MockClientError('invalidRequest', problem);
      }
      // The mock follows the backend's rules: an unassigned image role and cloud consent both stop it.
      const assignment = this.ctx.llmRoles.image;
      const profile =
        assignment == null ? undefined : this.ctx.llmProfiles.get(assignment.profileId);
      if (assignment == null) {
        throw new MockClientError('roleNotAssigned', 'No image model is set.');
      }
      if (profile === undefined) {
        throw new MockClientError('roleNotAssigned', 'The image endpoint no longer exists.');
      }
      if (profile.locality === 'cloud' && profile.consentedHost == null) {
        throw new MockClientError(
          'cloudImageNotAllowed',
          'This image endpoint is in the cloud and has no consent.',
        );
      }
      if (this.ctx.cancelledImageRequests.has(request.requestId)) {
        throw new MockClientError('cancelled', 'The generation was stopped.');
      }
      // The two ways a starting picture fails are refused here too, with the reasons the backend gives.
      const sourceProblem = mockSourceProblem(request.source);
      if (sourceProblem !== undefined) {
        throw new MockClientError('imageSourceUnusable', sourceProblem);
      }
      if (
        request.source != null &&
        (profile.capabilities ?? []).includes('dashscopeTasks') &&
        !(profile.capabilities ?? []).includes('imageGenerations')
      ) {
        throw new MockClientError(
          'imageSourceUnsupported',
          'this image endpoint cannot start from an existing picture',
        );
      }
      const generated = mockImageBatch(assignment.model, request);
      this.ctx.imageBatches.set(generated.generationId, generated.batch);
      return generated.dto;
    });
    // A stop asked for while the request was in flight is reported as one.
    if (this.ctx.cancelledImageRequests.has(request.requestId)) {
      this.ctx.imageBatches.delete(batch.generationId);
      throw new MockClientError('cancelled', 'The generation was stopped.');
    }
    return batch;
  }

  cancelImageGeneration(requestId: string): Promise<void> {
    return this.ctx.perform('cancelImageGeneration', undefined, () => {
      this.ctx.cancelledImageRequests.add(requestId);
    });
  }

  generatedImageBytes(
    generationId: string,
    imageId: string,
    original: boolean,
    signal?: AbortSignal,
  ): Promise<GeneratedImageBytes> {
    return this.ctx.perform('generatedImageBytes', signal, () => {
      const batch = this.ctx.imageBatches.get(generationId);
      if (batch === undefined || !batchIsLive(batch)) {
        throw new MockClientError('imageBatchExpired', 'These images are no longer held.');
      }
      const image = batch.images.get(imageId);
      if (image === undefined) {
        throw new MockClientError('notFound', 'No such generated image.');
      }
      return {
        // The mock's fixtures are already small, so the preview and the original are the same bytes.
        bytes: original ? image.bytes.slice() : image.bytes.slice(),
        mediaType: image.mediaType,
      };
    });
  }

  saveGeneratedImage(
    request: SaveGeneratedImageRequest,
    signal?: AbortSignal,
  ): Promise<SaveGeneratedImageResponse> {
    return this.ctx.perform('saveGeneratedImage', signal, () => {
      const receipt = mockImageSave(this.ctx.imageBatches, this.ctx.savedImages, {
        generationId: request.generationId,
        imageId: request.imageId,
        destination: request.destination,
        overwrite: request.overwrite ?? false,
      });
      // The mock has no disk; the saved location is recorded so a repeat save sees a conflict.
      this.ctx.savedImages.set(receipt.location.uri, {
        bytes: receipt.bytesWritten,
        promptEmbedded: receipt.promptEmbedded,
      });
      return receipt;
    });
  }

  discardImageBatch(generationId: string, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('discardImageBatch', signal, () => {
      this.ctx.imageBatches.delete(generationId);
    });
  }

  listLlmProfiles(signal?: AbortSignal): Promise<LlmProfile[]> {
    return this.ctx.perform('listLlmProfiles', signal, () =>
      [...this.ctx.llmProfiles.values()]
        .sort(
          (left, right) =>
            Number(right.id === this.ctx.activeLlmProfileId) -
            Number(left.id === this.ctx.activeLlmProfileId),
        )
        .map((profile) => structuredClone(profile)),
    );
  }

  createLlmProfile(request: SaveLlmProfileRequest, signal?: AbortSignal): Promise<LlmProfile> {
    return this.ctx.perform('createLlmProfile', signal, () =>
      structuredClone(this.addLlmProfile(request)),
    );
  }

  private addLlmProfile(request: SaveLlmProfileRequest): LlmProfile {
    requireProfileModel(request);
    this.ctx.llmProfileSequence += 1;
    const host = new URL(request.baseUrl).hostname.toLowerCase();
    const profile: LlmProfile = {
      ...structuredClone(request),
      protocol: mockWireProtocol(request),
      id: `00000000-0000-4000-8000-${String(this.ctx.llmProfileSequence).padStart(12, '0')}`,
      hasCredential: request.credential != null,
      locality:
        host === 'localhost' || host === '127.0.0.1' || host === '::1' ? 'loopback' : 'cloud',
      consentedHost: null,
    };
    this.ctx.llmProfiles.set(profile.id, profile);
    this.ctx.activeLlmProfileId ??= profile.id;
    return profile;
  }

  updateLlmProfile(
    profileId: string,
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return this.ctx.perform('updateLlmProfile', signal, () => {
      requireProfileModel(request);
      const current = this.ctx.requireLlmProfile(profileId);
      const host = new URL(request.baseUrl).hostname.toLowerCase();
      const endpoint = new URL(request.baseUrl).href.replace(/\/$/u, '');
      const oldEndpoint = new URL(current.baseUrl).href.replace(/\/$/u, '');
      const profile: LlmProfile = {
        ...structuredClone(request),
        protocol: mockWireProtocol(request),
        id: profileId,
        hasCredential: request.credential != null || current.hasCredential,
        locality:
          host === 'localhost' || host === '127.0.0.1' || host === '::1' ? 'loopback' : 'cloud',
        consentedHost: endpoint === oldEndpoint ? (current.consentedHost ?? null) : null,
      };
      this.ctx.llmProfiles.set(profileId, profile);
      return structuredClone(profile);
    });
  }

  deleteLlmProfile(
    profileId: string,
    _request: DeleteLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('deleteLlmProfile', signal, () => {
      this.ctx.requireLlmProfile(profileId);
      this.ctx.llmProfiles.delete(profileId);
      for (const role of ['chat', 'embeddings', 'image', 'vision'] as const) {
        if (this.ctx.llmRoles[role]?.profileId === profileId) {
          this.ctx.llmRoles = { ...this.ctx.llmRoles, [role]: null };
        }
      }
      if (this.ctx.activeLlmProfileId === profileId) {
        this.ctx.activeLlmProfileId = this.ctx.llmProfiles.keys().next().value;
      }
    });
  }

  cloneLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    return this.ctx.perform('cloneLlmProfile', signal, () => {
      const source = this.ctx.requireLlmProfile(profileId);
      this.ctx.llmProfileSequence += 1;
      const clone: LlmProfile = {
        ...structuredClone(source),
        id: `00000000-0000-4000-8000-${String(this.ctx.llmProfileSequence).padStart(12, '0')}`,
        name: `${source.name} copy`,
        hasCredential: false,
        consentedHost: null,
      };
      this.ctx.llmProfiles.set(clone.id, clone);
      return structuredClone(clone);
    });
  }

  exportLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileExport> {
    return this.ctx.perform('exportLlmProfile', signal, () => {
      const profile = this.ctx.requireLlmProfile(profileId);
      return structuredClone({
        name: profile.name,
        preset: profile.preset,
        baseUrl: profile.baseUrl,
        deployment: profile.deployment ?? null,
        apiVersion: profile.apiVersion ?? null,
        model: profile.model,
        advanced: profile.advanced,
        capabilities: profile.capabilities,
        redactFilenames: profile.redactFilenames,
      });
    });
  }

  classifyLlmEndpoint(baseUrl: string, signal?: AbortSignal): Promise<LlmEndpointLocality> {
    return this.ctx.perform('classifyLlmEndpoint', signal, () => mockEndpointLocality(baseUrl));
  }

  listLlmRoles(signal?: AbortSignal): Promise<LlmRoles> {
    return this.ctx.perform('listLlmRoles', signal, () => structuredClone(this.ctx.llmRoles));
  }

  setLlmRole(role: LlmRole, request: SaveLlmRoleRequest, signal?: AbortSignal): Promise<LlmRoles> {
    return this.ctx.perform('setLlmRole', signal, () => {
      const profile = this.ctx.requireLlmProfile(request.profileId);
      if (request.model.trim() === '') {
        throw new MockClientError('invalidRequest', 'A model is required');
      }
      // Only chat may reach the cloud without the flag; embeddings and images need it (0322, 0325).
      if (profile.locality === 'cloud' && role !== 'chat' && !request.allowCloud) {
        throw new MockClientError('invalidRequest', 'Cloud use is not allowed for this role', {
          reason: role === 'embeddings' ? 'llmCloudEmbeddingNotAllowed' : 'llmCloudImageNotAllowed',
        });
      }
      // An endpoint that only speaks an images contract cannot answer the chat role, and the
      // backend refuses the binding rather than failing at the provider (0325).
      if (role === 'chat' && !profile.capabilities.includes('chatCompletions')) {
        throw new MockClientError('invalidRequest', 'This endpoint cannot serve the chat role', {
          reason: 'llmProfileInvalid',
        });
      }
      if (role === 'vision' && !profile.capabilities.includes('vision')) {
        throw new MockClientError('invalidRequest', 'This endpoint cannot look at images', {
          reason: 'llmProfileInvalid',
        });
      }
      this.ctx.llmRoles = {
        ...this.ctx.llmRoles,
        [role]: {
          profileId: request.profileId,
          model: request.model,
          allowCloud: request.allowCloud,
          // Absent keeps the role's current default effort (task 0361).
          thinking: request.thinking ?? this.ctx.llmRoles[role]?.thinking ?? 'auto',
        },
      };
      return structuredClone(this.ctx.llmRoles);
    });
  }

  clearLlmRole(role: LlmRole, signal?: AbortSignal): Promise<LlmRoles> {
    return this.ctx.perform('clearLlmRole', signal, () => {
      this.ctx.llmRoles = { ...this.ctx.llmRoles, [role]: null };
      return structuredClone(this.ctx.llmRoles);
    });
  }

  grantLlmProfileConsent(profileId: string, signal?: AbortSignal): Promise<LlmProfile> {
    return this.ctx.perform('grantLlmProfileConsent', signal, () => {
      const profile = this.ctx.requireLlmProfile(profileId);
      const granted: LlmProfile = {
        ...profile,
        consentedHost:
          profile.locality === 'cloud' ? new URL(profile.baseUrl).href.replace(/\/$/u, '') : null,
      };
      this.ctx.llmProfiles.set(profileId, granted);
      return structuredClone(granted);
    });
  }

  activateLlmProfile(
    profileId: string,
    consent: boolean,
    signal?: AbortSignal,
  ): Promise<LlmProfile> {
    return this.ctx.perform('activateLlmProfile', signal, () => {
      const profile = this.ctx.requireLlmProfile(profileId);
      const endpoint = new URL(profile.baseUrl).href.replace(/\/$/u, '');
      if (profile.locality === 'cloud' && !consent && profile.consentedHost !== endpoint) {
        throw new MockClientError('invalidRequest', 'Cloud consent is required', {
          reason: 'cloudConsentRequired',
          host: new URL(profile.baseUrl).host,
        });
      }
      const activated: LlmProfile = {
        ...profile,
        consentedHost: profile.locality === 'cloud' ? endpoint : null,
      };
      this.ctx.llmProfiles.set(profileId, activated);
      this.ctx.activeLlmProfileId = profileId;
      return structuredClone(activated);
    });
  }

  testLlmProfile(profileId: string, signal?: AbortSignal): Promise<LlmProfileTestResult> {
    return this.ctx.perform('testLlmProfile', signal, () => {
      const profile = this.ctx.requireLlmProfile(profileId);
      const success = profile.model.trim().length > 0;
      const availableModels =
        profile.capabilities.includes('modelDiscovery') && profile.preset !== 'azureOpenAi'
          ? [profile.model, 'model-b']
          : null;
      return {
        profileId,
        provider: profile.preset,
        locality: profile.locality,
        success,
        category: success ? null : 'modelUnavailable',
        durationMs: 1,
        modelAvailable: success,
        availableModels,
        capabilities: [...profile.capabilities],
      };
    });
  }

  discoverLlmProfileModels(profileId: string, signal?: AbortSignal): Promise<string[]> {
    return this.ctx.perform('discoverLlmProfileModels', signal, () => {
      const profile = this.ctx.requireLlmProfile(profileId);
      return profile.capabilities.includes('modelDiscovery') && profile.preset !== 'azureOpenAi'
        ? [profile.model, 'model-b']
        : [];
    });
  }

  discoverLlmProfileDraftModels(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<string[]> {
    return this.ctx.perform('discoverLlmProfileDraftModels', signal, () =>
      request.capabilities.includes('modelDiscovery') && request.preset !== 'azureOpenAi'
        ? ['model-a', 'model-b']
        : [],
    );
  }

  discoverLlmProfileDraftModelLimits(
    request: SaveLlmProfileRequest,
    signal?: AbortSignal,
  ): Promise<LlmModelLimits> {
    return this.ctx.perform('discoverLlmProfileDraftModelLimits', signal, () => ({
      contextWindow: request.model === 'model-a' ? 131_072 : null,
      maximumAnswerTokens: request.model === 'model-a' ? 8_192 : null,
      contextWindowCap: 1_048_576,
      maximumAnswerTokensCap: 1_048_576,
    }));
  }

  previewDocumentSummary(
    request: PreviewDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummaryPreview> {
    return this.ctx.perform('previewDocumentSummary', signal, () => {
      const profile =
        request.profileId == null ? undefined : this.ctx.requireLlmProfile(request.profileId);
      const visualCount = mockSummaryVisualCount(request.target.location.uri);
      const imageInputAvailable = profile?.preset === 'ollama' && visualCount > 0;
      return {
        selectionFingerprint: `mock-summary-${request.target.entryId}`,
        representativeTokens: Math.min(request.inputTokenBudget, 72),
        sourceTokens: request.target.location.uri.includes('large-report') ? 12_288 : 72,
        textPreview: 'Overview\n\nA representative passage from the selected document.',
        textPreviewTruncated: request.target.location.uri.includes('large-report'),
        selectionMode:
          request.inputTokenBudget > 4_096 && !request.target.location.uri.includes('large-report')
            ? 'fullDocument'
            : 'representativePassages',
        sourcePassCount: request.target.location.uri.includes('large-report') ? 2 : 1,
        effectiveContextWindow: profile?.advanced.contextWindow ?? null,
        providerLimitVerified: profile?.preset === 'ollama',
        imageInputAvailable,
        includedImageCount: request.includeImages && imageInputAvailable ? visualCount : 0,
        omittedImageCount: 0,
        keyPassages: [
          {
            label: 'S1',
            chunkId: `mock-chunk-${request.target.entryId}`,
            content: 'Overview\n\nA representative passage from the selected document.',
            sectionPath: ['Overview'],
            provenance: '{"kind":"textLines","start_line":1,"end_line":3}',
            clusterPopulation: 1,
            weight: 1,
            structuralAnchor: true,
          },
        ],
        profile:
          profile === undefined
            ? null
            : {
                profileId: profile.id,
                profileName: profile.name,
                modelId: profile.model,
                locality: profile.locality,
              },
        reusedSelection: this.ctx.documentSummaries.has(request.target.entryId),
      };
    });
  }

  generateDocumentSummary(
    request: GenerateDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary> {
    return this.ctx.perform('generateDocumentSummary', signal, () => {
      const profile = this.ctx.requireLlmProfile(request.profileId);
      const expected = `mock-summary-${request.target.entryId}`;
      if (request.expectedSelectionFingerprint !== expected) {
        throw new MockClientError('invalidRequest', 'Document summary confirmation is stale', {
          reason: 'summaryConfirmationStale',
        });
      }
      const summary: DocumentSummary = {
        recordId: `mock-generated-${request.target.entryId}`,
        sourceGeneration: 1,
        profileId: profile.id,
        modelId: profile.model,
        supportingChunkIds: [`mock-chunk-${request.target.entryId}`],
        supportingWeights: [1],
        createdAtMs: Date.now(),
        brief: 'A concise document summary.',
        full: 'A fuller summary grounded in the selected document evidence.',
        stale: false,
      };
      this.ctx.documentSummaries.set(request.target.entryId, summary);
      return structuredClone(summary);
    });
  }

  getDocumentSummary(
    request: GetDocumentSummaryRequest,
    signal?: AbortSignal,
  ): Promise<DocumentSummary | null> {
    return this.ctx.perform('getDocumentSummary', signal, () => {
      const summary = this.ctx.documentSummaries.get(request.target.entryId);
      return summary === undefined ? null : structuredClone(summary);
    });
  }

  getCorpusThemeStatus(
    request: GetCorpusThemeStatusRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeStatus> {
    return this.ctx.perform('getCorpusThemeStatus', signal, () =>
      mockCorpusThemeStatus(request.facets ?? []),
    );
  }

  analyzeCorpusThemes(
    request: AnalyzeCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemesResponse> {
    return this.ctx.perform('analyzeCorpusThemes', signal, () =>
      mockCorpusThemeAnalysis(request.facets ?? []),
    );
  }

  analyzeVocabularyThemes(
    request: AnalyzeVocabularyThemesRequest,
    signal?: AbortSignal,
  ): Promise<VocabularyThemesResponse> {
    return this.ctx.perform('analyzeVocabularyThemes', signal, () => {
      const response = mockVocabularyThemeAnalysis(request.vocabularyId, request.facets ?? [], [
        ...this.analystDecisions.values(),
      ]);
      for (const concept of response.themes?.concepts ?? []) {
        concept.passages = concept.passages.map((hit) => {
          const stance = this.stanceVerdicts.get(
            stanceKey(request.vocabularyId, hit.originalConceptUri ?? '', hit.chunkHash ?? ''),
          );
          return stance === undefined ? hit : { ...hit, stance };
        });
      }
      return response;
    });
  }

  /** The mock reads instantly, cycling through the four stances. */
  verifyConceptHits(
    request: VerifyConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<VerifyConceptHitsResponse> {
    return this.ctx.perform('verifyConceptHits', signal, () => {
      const stances = ['promotes', 'neutralReport', 'refutes', 'unrelated'] as const;
      const themes = mockVocabularyThemeAnalysis(request.vocabularyId, request.facets ?? [], [
        ...this.analystDecisions.values(),
      ]).themes;
      let done = 0;
      for (const concept of themes?.concepts ?? []) {
        for (const hit of concept.passages) {
          const key = stanceKey(
            request.vocabularyId,
            hit.originalConceptUri ?? '',
            hit.chunkHash ?? '',
          );
          if (this.stanceVerdicts.has(key)) continue;
          this.stanceVerdicts.set(key, {
            stance: stances[this.stanceVerdicts.size % stances.length] ?? 'promotes',
            confidence: 0.8,
            rationale: `"${hit.passage.excerpt.slice(0, 60)}"`,
            target: null,
            model: 'mock',
            overruled: false,
          });
          done += 1;
        }
      }
      this.stanceStatus = {
        vocabularyId: request.vocabularyId,
        running: false,
        total: done,
        done,
        failed: 0,
        cancelled: false,
        error: null,
      };
      return { outcome: 'started' as const, provider: null, status: this.stanceStatus };
    });
  }

  private stanceStatusOf(vocabularyId: string): StanceJobStatus {
    return this.stanceStatus?.vocabularyId === vocabularyId
      ? this.stanceStatus
      : { vocabularyId, running: false, total: 0, done: 0, failed: 0, cancelled: false };
  }

  getThemeGaps(request: ThemeGapsRequest, signal?: AbortSignal): Promise<ThemeGaps> {
    return this.ctx.perform('getThemeGaps', signal, () => ({
      gaps: [
        {
          theme: 0,
          chunkCount: 4,
          unmatchedCount: 3,
          passages: [],
          sources: [{ sourceId: 'mock-source', title: request.vocabularyId, passages: 3 }],
        },
      ],
    }));
  }

  proposeThemeConcept(
    request: ProposeThemeConceptRequest,
    signal?: AbortSignal,
  ): Promise<ProposedConcept> {
    return this.ctx.perform('proposeThemeConcept', signal, () => ({
      candidateId: `theme-${request.theme}`,
      status: 'pending' as const,
    }));
  }

  listCases(request: ListCasesRequest, signal?: AbortSignal): Promise<readonly Case[]> {
    return this.ctx.perform('listCases', signal, () => this.cases.list(request));
  }

  updateCase(request: UpdateCaseRequest, signal?: AbortSignal): Promise<Case> {
    return this.ctx.perform('updateCase', signal, () => this.cases.update(request));
  }

  exportCase(request: ExportCaseRequest, signal?: AbortSignal): Promise<ExportedCase> {
    return this.ctx.perform('exportCase', signal, () => this.cases.export(request));
  }

  verifyCaseManifest(request: VerifyManifestRequest, signal?: AbortSignal): Promise<ManifestCheck> {
    return this.ctx.perform('verifyCaseManifest', signal, () => this.cases.verify(request));
  }

  analyzeConceptCounts(
    request: ConceptAnalysisRequest,
    signal?: AbortSignal,
  ): Promise<ConceptAnalysis> {
    return this.ctx.perform('analyzeConceptCounts', signal, () => mockConceptAnalysis(request));
  }

  listConceptRecords(
    request: ConceptRecordsRequest,
    signal?: AbortSignal,
  ): Promise<ConceptRecords> {
    return this.ctx.perform('listConceptRecords', signal, () => mockConceptRecords(request));
  }

  findBestSentence(request: BestSentenceRequest, signal?: AbortSignal): Promise<BestSentence> {
    return this.ctx.perform('findBestSentence', signal, () => {
      const sentence = request.text.split(/(?<=[.!?])\s+/u)[0];
      return sentence === undefined ? {} : { sentence };
    });
  }

  getLabellingJobs(signal?: AbortSignal): Promise<LabellingJobs> {
    // The mock labels within the analysis itself, so no job ever runs.
    return this.ctx.perform('getLabellingJobs', signal, () => ({ jobs: [] }));
  }

  cancelLabellingJob(
    _request: CancelLabellingJobRequest,
    signal?: AbortSignal,
  ): Promise<LabellingJobs> {
    return this.ctx.perform('cancelLabellingJob', signal, () => ({ jobs: [] }));
  }

  getStanceJobStatus(request: StanceJobRequest, signal?: AbortSignal): Promise<StanceJobStatus> {
    return this.ctx.perform('getStanceJobStatus', signal, () =>
      this.stanceStatusOf(request.vocabularyId),
    );
  }

  cancelStanceJob(request: StanceJobRequest, signal?: AbortSignal): Promise<StanceJobStatus> {
    return this.ctx.perform('cancelStanceJob', signal, () =>
      this.stanceStatusOf(request.vocabularyId),
    );
  }

  overruleStance(request: OverruleStanceRequest, signal?: AbortSignal): Promise<Stance> {
    return this.ctx.perform('overruleStance', signal, () => {
      const key = stanceKey(request.vocabularyId, request.conceptUri, request.chunkHash);
      const current = this.stanceVerdicts.get(key);
      if (current === undefined) throw new Error('no verdict for this passage');
      const verdict = { ...current, stance: request.stance, overruled: true };
      this.stanceVerdicts.set(key, verdict);
      return verdict.stance;
    });
  }

  sampleConceptHits(
    request: SampleConceptHitsRequest,
    signal?: AbortSignal,
  ): Promise<ConceptReviewSample> {
    return this.ctx.perform('sampleConceptHits', signal, () => {
      const vocabulary = this.ctx.semanticVocabularies.find(
        ({ id }) => id === request.vocabularyId,
      );
      if (
        vocabulary === undefined ||
        !vocabulary.concepts.some(({ uri }) => uri === request.conceptUri)
      ) {
        throw new MockClientError('notFound', 'Vocabulary concept not found');
      }
      const requested = request.sampleSize ?? 30;
      if (!Number.isInteger(requested) || requested < 1 || requested > 200) {
        throw new MockClientError('invalidRequest', 'Review sample size must be between 1 and 200');
      }
      if (
        request.seed != null &&
        (typeof request.seed !== 'string' || !/^[0-9]+$/u.test(request.seed))
      ) {
        throw new MockClientError('invalidRequest', 'Review sample seed is invalid');
      }
      const seedValue = BigInt(request.seed ?? String(this.reviewSeedSequence++));
      if (seedValue > MOCK_U64_MAX) {
        throw new MockClientError('invalidRequest', 'Review sample seed is invalid');
      }
      const facets = request.facets ?? [];
      const decisions = [...this.analystDecisions.values()];
      const all = mockConceptReviewPassages(
        request.vocabularyId,
        request.conceptUri,
        facets,
        decisions,
      );
      const eligible = all.filter((passage) => passage.decision == null);
      const key = JSON.stringify([request.vocabularyId, request.conceptUri, facets]);
      const seed = seedValue.toString();
      const existing = this.reviewSamples.get(key);
      const reread =
        request.seed == null
          ? existing !== undefined && existing.drawn > 0
          : existing?.seed === seed && existing.requested === requested;
      if (existing !== undefined && reread) {
        const current = new Map(
          all.map((passage) => [`${passage.passage.chunkId}\0${passage.chunkHash}`, passage]),
        );
        const passages = existing.passages.map((passage) => {
          const updated = current.get(`${passage.passage.chunkId}\0${passage.chunkHash}`);
          return updated ?? passage;
        });
        const reviewed = passages.filter((passage) => passage.decision != null).length;
        const confirmed = passages.filter((passage) => passage.decision === 'confirm').length;
        const sample: ConceptReviewSample = {
          ...existing,
          eligible: eligible.length,
          passages,
          precision: mockWilsonPrecision(confirmed, reviewed),
        };
        this.reviewSamples.set(key, sample);
        return structuredClone(sample);
      }
      const passages = mockDrawReviewSample(eligible, requested, seedValue);
      const sample: ConceptReviewSample = {
        seed,
        requested,
        drawn: passages.length,
        eligible: eligible.length,
        passages,
        precision: null,
      };
      this.reviewSamples.set(key, sample);
      return structuredClone(sample);
    });
  }

  recordAnalystDecision(
    request: RecordAnalystDecisionRequest,
    signal?: AbortSignal,
  ): Promise<AnalystDecisionAck> {
    return this.ctx.perform('recordAnalystDecision', signal, () => {
      const vocabulary = this.ctx.semanticVocabularies.find(
        ({ id }) => id === request.vocabularyId,
      );
      if (
        vocabulary === undefined ||
        !vocabulary.concepts.some(({ uri }) => uri === request.conceptUri)
      ) {
        throw new MockClientError('notFound', 'Vocabulary concept not found');
      }
      if (
        request.decision === 'reassign' &&
        (request.targetConceptUri == null ||
          request.targetConceptUri === request.conceptUri ||
          !vocabulary.concepts.some(({ uri }) => uri === request.targetConceptUri))
      ) {
        throw new MockClientError('invalidRequest', 'Unknown reassignment target');
      }
      if (request.decision !== 'reassign' && request.targetConceptUri != null) {
        throw new MockClientError('invalidRequest', 'Unexpected reassignment target');
      }
      if (
        request.note != null &&
        (utf8Length(request.note) > 1_024 || request.note.includes('\0'))
      ) {
        throw new MockClientError('invalidRequest', 'Analyst note is invalid');
      }
      if (request.chunkHash !== mockChunkHash(request.recordId)) {
        throw new MockClientError('invalidRequest', 'Chunk content hash does not match');
      }
      if (
        mockConceptPassage(request.conceptUri, request.recordId, request.facets ?? []) === undefined
      ) {
        throw new MockClientError('notFound', 'Vocabulary passage not found');
      }
      const decision: AnalystDecision = {
        vocabularyId: request.vocabularyId,
        conceptUri: request.conceptUri,
        recordId: request.recordId,
        chunkHash: request.chunkHash,
        decision: request.decision,
        ...(request.targetConceptUri == null ? {} : { targetConceptUri: request.targetConceptUri }),
        atMs: Date.now(),
        ...(request.note == null ? {} : { note: request.note }),
      };
      this.analystDecisions.set(
        mockAnalystDecisionKey(
          decision.vocabularyId,
          decision.conceptUri,
          decision.recordId,
          decision.chunkHash,
        ),
        decision,
      );
      const decisionsForConcept = [...this.analystDecisions.values()].filter(
        (candidate) =>
          candidate.vocabularyId === decision.vocabularyId &&
          candidate.conceptUri === decision.conceptUri,
      ).length;
      return { decision: structuredClone(decision), decisionsForConcept };
    });
  }

  applyAnalystExamples(
    request: ApplyAnalystExamplesRequest,
    signal?: AbortSignal,
  ): Promise<ApplyAnalystExamplesResponse> {
    return this.ctx.perform('applyAnalystExamples', signal, () => {
      const vocabularyIndex = this.ctx.semanticVocabularies.findIndex(
        ({ id }) => id === request.vocabularyId,
      );
      const vocabulary = this.ctx.semanticVocabularies[vocabularyIndex];
      if (vocabulary === undefined) throw new MockClientError('notFound', 'Vocabulary not found');
      const concept = vocabulary.concepts.find(({ uri }) => uri === request.conceptUri);
      if (concept === undefined) {
        throw new MockClientError('notFound', 'Vocabulary concept not found');
      }
      const positive: string[] = [];
      const negative: string[] = [];
      for (const decision of this.analystDecisions.values()) {
        if (
          decision.vocabularyId !== request.vocabularyId ||
          decision.conceptUri !== request.conceptUri ||
          decision.decision === 'reassign'
        ) {
          continue;
        }
        const passage = mockConceptPassage(
          decision.conceptUri,
          decision.recordId,
          request.facets ?? [],
        );
        if (passage === undefined) continue;
        (decision.decision === 'confirm' ? positive : negative).push(passage.excerpt);
      }
      const currentExamples = concept.example ?? [];
      const currentNegativeExamples = concept.procyonNegativeExample ?? [];
      const examples = [...currentExamples];
      for (const text of positive) if (!examples.includes(text)) examples.push(text);
      const negativeExamples = currentNegativeExamples.filter((text) => !examples.includes(text));
      for (const text of negative) {
        if (!examples.includes(text) && !negativeExamples.includes(text)) {
          negativeExamples.push(text);
        }
      }
      const changed =
        examples.length !== currentExamples.length ||
        negativeExamples.length !== currentNegativeExamples.length ||
        examples.some((text, index) => text !== currentExamples[index]) ||
        negativeExamples.some((text, index) => text !== currentNegativeExamples[index]);
      const updatedConcept = {
        ...concept,
        example: examples,
        procyonNegativeExample: negativeExamples,
      };
      this.ctx.semanticVocabularies[vocabularyIndex] = {
        ...vocabulary,
        concepts: vocabulary.concepts.map((candidate) =>
          candidate.uri === request.conceptUri ? updatedConcept : candidate,
        ),
        revision: changed ? vocabulary.revision + 1 : vocabulary.revision,
      };
      return {
        vocabularyId: request.vocabularyId,
        conceptUri: request.conceptUri,
        positiveExamples: examples.length,
        negativeExamples: negativeExamples.length,
        // The mock's few passages never reach labelling's limit.
        skippedExamples: 0,
        revision: changed ? vocabulary.revision + 1 : vocabulary.revision,
      };
    });
  }

  exportCorpusThemes(
    request: ExportCorpusThemesRequest,
    signal?: AbortSignal,
  ): Promise<ExportCorpusThemesResponse> {
    return this.ctx.perform('exportCorpusThemes', signal, () => {
      const analysis = mockCorpusThemeAnalysis(request.facets ?? []);
      if (analysis.outcome !== 'ready' || analysis.themes == null) {
        throw new MockClientError('invalidRequest', 'there are no themes to export');
      }
      const themes = analysis.themes;
      const chosen = request.themes ?? [];
      if (chosen.some((id) => !themes.themes.some((theme) => theme.id === id))) {
        throw new MockClientError('invalidRequest', 'unknown theme id');
      }
      const exportable = themes.themes.filter(
        (theme) => chosen.length === 0 || chosen.includes(theme.id),
      );
      if (exportable.length === 0) {
        throw new MockClientError('invalidRequest', 'there are no themes to export');
      }
      return {
        location: request.destination,
        bytesWritten: 0,
        themeCount: exportable.length,
      };
    });
  }

  getCorpusThemeSources(
    request: GetCorpusThemeSourcesRequest,
    signal?: AbortSignal,
  ): Promise<CorpusThemeSources> {
    return this.ctx.perform('getCorpusThemeSources', signal, () => {
      const themes = mockCorpusThemes(request.facets ?? []);
      if (request.fingerprint !== themes.fingerprint) {
        throw new MockClientError('invalidRequest', 'the corpus themes are out of date', {
          reason: 'corpusThemesStale',
        });
      }
      const sourceIds = themes.documentMixtures
        .filter((mixture) =>
          mixture.shares.some((share) => (share.theme ?? null) === (request.theme ?? null)),
        )
        .map((mixture) => mixture.sourceId);
      return { sourceIds, truncated: false };
    });
  }

  previewRag(request: PreviewRagRequest, signal?: AbortSignal): Promise<RagPreview> {
    return this.ctx.perform('previewRag', signal, () => {
      const requestedStrategy = request.retrievalStrategy ?? 'singleQuery';
      const plannedQueries =
        requestedStrategy === 'multiQuery'
          ? [
              request.question,
              `${request.question} key facts`,
              `${request.question} supporting details`,
            ]
          : [request.question];
      return {
        appliedStrategy: requestedStrategy,
        coverage: {
          eligible: 3,
          indexed: 3,
          pending: 0,
          failed: 0,
          excluded: 0,
          stale: 0,
          unavailable: 0,
        },
        evidence: [
          {
            available: true,
            excerpt: `Mock indexed evidence relevant to "${request.question}".`,
            generated: false,
            label: 'C1',
            sourceId: 'mock-source-1',
            provenance: 'section 1',
            score: 0.91,
            sectionPath: ['Overview'],
            stale: false,
            title: 'Example indexed document',
          },
        ],
        evidenceTokens: 18,
        fallbackReason: null,
        fusionVersion: requestedStrategy === 'multiQuery' ? 'reciprocal-rank-fusion/1' : null,
        insufficient: false,
        locality: 'loopback',
        plannedQueries,
        plannerVersion: requestedStrategy === 'multiQuery' ? 'grounded-rag-query-planner/1' : null,
        profileId: request.profileId,
        profileName: 'Local mock profile',
        requestedStrategy,
        retrievalFingerprint: `mock-rag-${request.profileId}-${requestedStrategy}-${request.question}`,
        scope: structuredClone(request.scope),
      };
    });
  }

  generateRagAnswer(
    request: GenerateRagAnswerRequest,
    signal?: AbortSignal,
  ): Promise<GenerateRagAnswerResponse> {
    return this.ctx.perform('generateRagAnswer', signal, () => {
      const requestedStrategy = request.retrievalStrategy ?? 'singleQuery';
      const expectedFingerprint = `mock-rag-${request.profileId}-${requestedStrategy}-${request.question}`;
      if (request.expectedRetrievalFingerprint !== expectedFingerprint) {
        throw new MockClientError(
          'knowledgeEvidenceRefreshRequired',
          'Ask evidence confirmation is stale',
        );
      }
      const preview: RagPreview = {
        appliedStrategy: requestedStrategy,
        coverage: {
          eligible: 3,
          indexed: 3,
          pending: 0,
          failed: 0,
          excluded: 0,
          stale: 0,
          unavailable: 0,
        },
        evidence: [
          {
            available: true,
            excerpt: `Mock indexed evidence relevant to "${request.question}".`,
            generated: false,
            label: 'C1',
            sourceId: 'mock-source-1',
            provenance: 'section 1',
            score: 0.91,
            sectionPath: ['Overview'],
            stale: false,
            title: 'Example indexed document',
          },
        ],
        evidenceTokens: 18,
        fallbackReason: null,
        fusionVersion: requestedStrategy === 'multiQuery' ? 'reciprocal-rank-fusion/1' : null,
        insufficient: false,
        locality: 'loopback',
        plannedQueries:
          requestedStrategy === 'multiQuery'
            ? [
                request.question,
                `${request.question} key facts`,
                `${request.question} supporting details`,
              ]
            : [request.question],
        plannerVersion: requestedStrategy === 'multiQuery' ? 'grounded-rag-query-planner/1' : null,
        profileId: request.profileId,
        profileName: 'Local mock profile',
        requestedStrategy,
        retrievalFingerprint: expectedFingerprint,
        scope: structuredClone(request.scope),
      };
      const answer: RagAnswer = {
        text: 'This answer is grounded in the selected local evidence [C1].',
        citations: [
          {
            generated: false,
            label: 'C1',
            provenance: 'section 1',
            sourceId: 'mock-source-1',
            stale: false,
            unavailable: false,
          },
        ],
        modelKnowledgeAllowed: request.allowModelKnowledge,
      };
      const conversationId =
        request.conversationId ?? `rag-${this.ctx.ephemeralRagConversations.size + 1}`;
      const existing = this.ctx.ephemeralRagConversations.get(conversationId);
      if (
        existing !== undefined &&
        (existing.profileId !== request.profileId ||
          existing.scope.kind !== request.scope.kind ||
          existing.modelKnowledgeAllowed !== request.allowModelKnowledge ||
          existing.retrievalStrategy !== requestedStrategy)
      ) {
        throw new MockClientError(
          'invalidRequest',
          'Conversation profile, scope, and knowledge mode cannot change',
          { reason: 'conversationImmutable' },
        );
      }
      this.ctx.ephemeralRagConversations.set(conversationId, {
        id: conversationId,
        modelKnowledgeAllowed: request.allowModelKnowledge,
        profileId: request.profileId,
        retrievalStrategy: requestedStrategy,
        scope: structuredClone(request.scope),
        storageBytes: 0,
        turns: [...(existing?.turns ?? []), { question: request.question, answer }],
      });
      return {
        conversationId,
        events: [
          { type: 'retrieval', preview },
          { type: 'token', text: answer.text },
          { type: 'done', answer },
        ],
      };
    });
  }

  saveRagConversation(
    request: SaveRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation> {
    return this.ctx.perform('saveRagConversation', signal, () => {
      const conversation = this.ctx.ephemeralRagConversations.get(request.conversationId);
      if (conversation === undefined || conversation.scope.workspaceId !== request.workspaceId) {
        throw new MockClientError('notFound', 'Ask conversation not found');
      }
      const saved = {
        ...structuredClone(conversation),
        storageBytes: JSON.stringify(conversation).length,
      };
      this.ctx.ragConversations.set(saved.id, saved);
      return structuredClone(saved);
    });
  }

  listSavedRagConversations(
    workspaceId: WorkspaceId,
    signal?: AbortSignal,
  ): Promise<SavedRagConversation[]> {
    return this.ctx.perform('listSavedRagConversations', signal, () =>
      [...this.ctx.ragConversations.values()]
        .filter((conversation) => conversation.scope.workspaceId === workspaceId)
        .map((conversation) => structuredClone(conversation)),
    );
  }

  deleteRagConversation(
    request: DeleteRagConversationRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('deleteRagConversation', signal, () => {
      const conversation = this.ctx.ragConversations.get(request.conversationId);
      if (conversation === undefined) {
        throw new MockClientError('notFound', 'Ask conversation not found');
      }
      this.ctx.ragConversations.delete(request.conversationId);
    });
  }

  resolveRagCitation(
    request: ResolveRagCitationRequest,
    signal?: AbortSignal,
  ): Promise<ResolvedRagCitation> {
    return this.ctx.perform('resolveRagCitation', signal, () => {
      if (request.sourceId !== 'mock-source-1') {
        throw new MockClientError('notFound', 'Citation not found');
      }
      return {
        entryId: '11111111-1111-4111-8111-111111111111',
        location: { providerId: 'local', uri: 'file:///documents/report.txt' },
        available: true,
      };
    });
  }

  /**
   * Reports full-text retrieval, no query embeddings, and answer generation
   * only when this host has a saved generation profile (task 0207). Search
   * never depends on the answer capability.
   */
  getKnowledgeCapabilities(signal?: AbortSignal): Promise<KnowledgeCapabilities> {
    return this.ctx.perform('getKnowledgeCapabilities', signal, () =>
      mockKnowledgeCapabilities(this.ctx.llmProfiles.size > 0),
    );
  }

  listKnowledgeRoots(
    request: ListKnowledgeRootsRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeRoot[]> {
    return this.ctx.perform('listKnowledgeRoots', signal, () => {
      if (request.workspaceId.length === 0) {
        throw new MockClientError('workspaceRequired', 'Knowledge roots require a workspace');
      }
      return mockKnowledgeRoots();
    });
  }

  parseKnowledgeQuery(
    request: ParseKnowledgeQueryRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeQueryInterpretation> {
    return this.ctx.perform('parseKnowledgeQuery', signal, () =>
      parseMockKnowledgeQuery(request.text),
    );
  }

  planKnowledgeSearch(
    request: PlanKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchPlan> {
    return this.ctx.perform('planKnowledgeSearch', signal, () => this.ctx.knowledgePlan(request));
  }

  /**
   * Runs the deterministic no-LLM search. Cancellation is honoured both ways:
   * an aborted `signal` rejects, and a `cancelKnowledgeSearch` for the same
   * `requestId` (which is how the Tauri host cancels) makes the in-flight
   * search reject with the same `AbortError`.
   *
   * An already-aborted signal rejects before anything else is inspected, so a
   * cancelled request never reports a capability or validation failure the
   * caller did not actually wait for - the same order the desktop host uses.
   */
  async executeKnowledgeSearch(
    request: ExecuteKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSearchResult> {
    if (signal?.aborted === true) {
      throw new DOMException('The operation was aborted.', 'AbortError');
    }
    // Validate the complete draft before route availability or cancellation
    // registration can mask an invalid facet DTO.
    const plan = this.ctx.knowledgePlan(request);
    if (mockKnowledgeRouteUnavailable(request.mode ?? 'hybrid')) {
      throw new MockClientError('unavailable', 'Semantic retrieval is unavailable');
    }
    const controller = new AbortController();
    const forward = (): void => controller.abort();
    signal?.addEventListener('abort', forward, { once: true });
    this.ctx.knowledgeSearches.set(request.requestId, controller);
    try {
      const result = await this.ctx.perform('executeKnowledgeSearch', controller.signal, () =>
        executeMockKnowledgeSearch(request.requestId, plan, this.ctx.llmProfiles.size > 0),
      );
      if (controller.signal.aborted) {
        throw new DOMException('The operation was aborted.', 'AbortError');
      }
      // Retaining the displayed set is the only bridge to an optional answer:
      // answering later reads this, never a fresh retrieval (task 0207).
      this.ctx.knowledgeEvidence.record(result.evidenceFingerprint, {
        workspaceId: request.scope.workspaceId,
        evidence: result.evidence.map((row) => structuredClone(row)),
      });
      return result;
    } finally {
      signal?.removeEventListener('abort', forward);
      this.ctx.knowledgeSearches.delete(request.requestId);
    }
  }

  /**
   * Cancellation is applied immediately rather than behind the simulated
   * latency, because a cancel that arrives after the work it cancels would
   * never be observable - the desktop host registers the same `requestId` with
   * its coordinator before the search starts.
   */
  cancelKnowledgeSearch(
    request: CancelKnowledgeSearchRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    this.ctx.knowledgeSearches.get(request.requestId)?.abort();
    this.ctx.knowledgeSearches.delete(request.requestId);
    return this.ctx.perform('cancelKnowledgeSearch', signal, () => undefined);
  }

  resolveKnowledgeSource(
    request: ResolveKnowledgeSourceRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeSourceLocation> {
    return this.ctx.perform('resolveKnowledgeSource', signal, () => {
      if (request.workspaceId.length === 0) {
        throw new MockClientError('workspaceRequired', 'Knowledge sources require a workspace');
      }
      const resolved = resolveMockKnowledgeSource(request.sourceId);
      if (resolved === undefined) {
        throw new MockClientError('notFound', 'Knowledge source not found');
      }
      return resolved;
    });
  }

  /**
   * Answers from an evidence set an earlier search already displayed (task
   * 0207). Nothing here retrieves: an unknown, evicted, or differently
   * authorized fingerprint is refused with `knowledgeEvidenceRefreshRequired`,
   * so the user must run Search again rather than have retrieval reappear.
   *
   * Cancellation is honoured both ways, exactly like a knowledge search: an
   * aborted `signal` rejects, and a `cancelKnowledgeAnswer` for the same
   * `requestId` (which is how the desktop host cancels) makes the in-flight
   * generation reject with the same `AbortError`.
   */
  async generateKnowledgeAnswer(
    request: GenerateKnowledgeAnswerRequest,
    signal?: AbortSignal,
  ): Promise<KnowledgeAnswer> {
    if (signal?.aborted === true) {
      throw new DOMException('The operation was aborted.', 'AbortError');
    }
    const controller = new AbortController();
    const forward = (): void => controller.abort();
    signal?.addEventListener('abort', forward, { once: true });
    this.ctx.knowledgeAnswers.set(request.requestId, controller);
    try {
      const answer = await this.ctx.perform('generateKnowledgeAnswer', controller.signal, () => {
        const retained = this.ctx.knowledgeEvidence.get(
          request.evidenceFingerprint,
          request.workspaceId,
        );
        if (retained === undefined) {
          throw new MockClientError(
            'knowledgeEvidenceRefreshRequired',
            'The inspected evidence set is no longer available; search again to answer.',
          );
        }
        const profile = this.ctx.llmProfiles.get(request.profileId);
        if (profile === undefined) {
          throw new MockClientError('unavailable', 'No generation profile is configured');
        }
        return buildMockKnowledgeAnswer({
          requestId: request.requestId,
          evidenceFingerprint: request.evidenceFingerprint,
          profileId: profile.id,
          profileName: profile.name,
          locality: profile.locality,
          allowModelKnowledge: request.allowModelKnowledge ?? false,
          evidence: retained.evidence,
        });
      });
      if (controller.signal.aborted) {
        throw new DOMException('The operation was aborted.', 'AbortError');
      }
      return answer;
    } finally {
      signal?.removeEventListener('abort', forward);
      this.ctx.knowledgeAnswers.delete(request.requestId);
    }
  }

  /**
   * Cancellation is applied immediately rather than behind the simulated
   * latency, mirroring {@link cancelKnowledgeSearch}: the desktop host
   * registers the same `requestId` before generation starts.
   */
  cancelKnowledgeAnswer(
    request: CancelKnowledgeAnswerRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    this.ctx.knowledgeAnswers.get(request.requestId)?.abort();
    this.ctx.knowledgeAnswers.delete(request.requestId);
    return this.ctx.perform('cancelKnowledgeAnswer', signal, () => undefined);
  }
}

/** The list-row view of a mock conversation: no messages. */
function summaryOf(conversation: ChatConversation): ChatConversationSummary {
  return {
    id: conversation.id,
    title: conversation.title,
    updatedAt: conversation.updatedAt,
    messageCount: conversation.messages.length,
  };
}

/** As the backend: a profile without a model is not valid. */
/** What the backend saves: the person's choice, else what the address names, else OpenAI chat. */
function mockWireProtocol(request: SaveLlmProfileRequest): LlmWireProtocol {
  if (request.protocol != null) return request.protocol;
  const host = new URL(request.baseUrl).hostname.toLowerCase();
  if (host === 'api.anthropic.com') return 'anthropic_messages';
  if (host === 'generativelanguage.googleapis.com') return 'gemini';
  return 'open_ai_chat';
}

function requireProfileModel(request: SaveLlmProfileRequest): void {
  if (request.model.trim() === '') {
    throw new MockClientError('invalidRequest', 'A model is required', {
      reason: 'llmProfileInvalid',
    });
  }
}

function chatRecord(
  records: Map<string, { workspaceId: string; conversation: ChatConversation }>,
  workspaceId: WorkspaceId,
  conversationId: string,
): { workspaceId: string; conversation: ChatConversation } {
  const record = records.get(conversationId);
  if (record === undefined || record.workspaceId !== workspaceId) {
    throw new MockClientError('notFound', 'Chat conversation not found');
  }
  return record;
}
