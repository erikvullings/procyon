export type ConceptCandidateStatus = 'pending' | 'accepted' | 'rejected';

export interface LabellingConfig {
  readonly spreadFactor: number;
  readonly minScore: number;
  readonly maxConceptsPerChunk: number;
  /** @deprecated Legacy wire compatibility; exact lexical matching ignores this value. */
  readonly lexicalFuzzyDistance: number;
}

export const DEFAULT_LABELLING_CONFIG: Readonly<LabellingConfig> = Object.freeze({
  spreadFactor: 6,
  minScore: 0.2,
  maxConceptsPerChunk: 3,
  lexicalFuzzyDistance: 0,
});

export function labellingConfigOrDefault(
  config: Partial<LabellingConfig> | undefined,
): LabellingConfig {
  return {
    spreadFactor: config?.spreadFactor ?? DEFAULT_LABELLING_CONFIG.spreadFactor,
    minScore: config?.minScore ?? DEFAULT_LABELLING_CONFIG.minScore,
    maxConceptsPerChunk:
      config?.maxConceptsPerChunk ?? DEFAULT_LABELLING_CONFIG.maxConceptsPerChunk,
    lexicalFuzzyDistance:
      config?.lexicalFuzzyDistance ?? DEFAULT_LABELLING_CONFIG.lexicalFuzzyDistance,
  };
}

export function isLabellingConfigValid(config: LabellingConfig): boolean {
  return (
    Number.isFinite(config.spreadFactor) &&
    config.spreadFactor >= 0 &&
    config.spreadFactor <= 100 &&
    Number.isFinite(config.minScore) &&
    config.minScore >= 0 &&
    config.minScore <= 1 &&
    Number.isInteger(config.maxConceptsPerChunk) &&
    config.maxConceptsPerChunk >= 1 &&
    config.maxConceptsPerChunk <= 32 &&
    Number.isInteger(config.lexicalFuzzyDistance) &&
    config.lexicalFuzzyDistance >= 0 &&
    config.lexicalFuzzyDistance <= 2
  );
}

export interface SkosConcept {
  readonly uri: string;
  readonly prefLabels: Readonly<Record<string, string>>;
  readonly altLabels: Readonly<Record<string, readonly string[]>>;
  readonly exactAltLabels?: Readonly<Record<string, readonly string[]>>;
  readonly definitions: Readonly<Record<string, string>>;
  readonly scopeNotes: Readonly<Record<string, string>>;
  readonly example?: readonly string[];
  readonly hiddenLabel?: readonly string[];
  readonly procyonNegativeExample?: readonly string[];
  readonly broader: readonly string[];
  readonly narrower: readonly string[];
  readonly related: readonly string[];
  readonly extensions: Readonly<Record<string, unknown>>;
}

export interface ConceptCandidate {
  readonly id: string;
  readonly label: string;
  readonly synonyms: readonly string[];
  readonly supportingChunkIds: readonly string[];
  readonly confidence: number;
  readonly corpusFrequency: number;
  readonly status: ConceptCandidateStatus;
  /** Passages that would become the concept's examples. */
  readonly examples?: readonly string[];
  /** Existing concept that would be its parent. */
  readonly broader?: string | null;
}

export interface SemanticVocabulary {
  readonly id: string;
  readonly name: string;
  readonly concepts: readonly SkosConcept[];
  readonly workspaceIds: readonly string[];
  readonly rootIds: readonly string[];
  readonly reviewQueue: readonly ConceptCandidate[];
  readonly revision: number;
  readonly extensions?: Readonly<Record<string, unknown>>;
  readonly labellingConfig?: LabellingConfig;
}

export interface UpdateSemanticVocabularyLabellingRequest {
  readonly vocabularyId: string;
  readonly labellingConfig: LabellingConfig;
}

export interface AttachSemanticVocabularyRequest {
  readonly vocabularyId: string;
  readonly workspaceId?: string;
  readonly rootId?: string;
}

export interface ReviewConceptCandidateRequest {
  readonly vocabularyId: string;
  readonly candidateId: string;
  readonly action: 'accept' | 'edit' | 'reject';
  readonly conceptUri?: string;
  readonly preferredLabel?: string;
}

export interface DeleteSemanticVocabularyImpact {
  readonly vocabularyId: string;
  readonly affectedWorkspaceIds: readonly string[];
  readonly affectedRootIds: readonly string[];
  readonly requiresConfirmation: boolean;
  readonly deleted: boolean;
}

/** What a SKOS file holds, before anything is imported. */
export interface SkosDocument {
  readonly schemes: readonly {
    readonly uri: string;
    readonly name: string;
    readonly concepts: number;
  }[];
  readonly unknownPredicates: readonly string[];
}
