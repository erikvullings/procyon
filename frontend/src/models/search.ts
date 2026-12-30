import type { Location } from './location';

export type SearchNameMode = 'substring' | 'glob';
export type SearchMode = 'name' | 'content' | 'semantic' | 'concept' | 'tag';
export type SemanticSearchScope = 'currentFolder' | 'entireLibrary' | 'enrolledRoots';
export type ConceptHierarchyScope = 'exact' | 'narrower' | 'broader' | 'broaderAndNarrower';
export type SearchEntryKind = 'file' | 'directory' | 'symlink';
export type SearchGitStatus = 'clean' | 'modified' | 'staged' | 'untracked' | 'ignored';
export type SearchPredicateKind =
  | 'name'
  | 'entryKind'
  | 'mimeType'
  | 'size'
  | 'modifiedTime'
  | 'content'
  | 'semantic'
  | 'gitStatus'
  | 'tags'
  | 'metadata';

/** How a search result set is being populated by the backend. */
export type SearchExecutionMode = 'indexed' | 'liveRecursive' | 'mixed' | 'semantic';

export interface SearchQuery {
  readonly schemaVersion: 1 | 2 | 3;
  readonly mode?: SearchMode;
  readonly scope: {
    readonly locations: readonly Location[];
    readonly recurse: boolean;
    readonly showHidden: boolean;
    /** Skip what `.gitignore`, `.ignore` and git's exclude files ignore (task 0523). */
    readonly respectIgnoreFiles?: boolean;
    readonly excludedFileNames?: readonly string[];
    readonly excludedDirectoryNames?: readonly string[];
  };
  readonly name?: {
    readonly pattern: string;
    readonly mode: SearchNameMode;
    readonly caseSensitive: boolean;
  };
  readonly entryKinds: readonly SearchEntryKind[];
  readonly mimeTypes: readonly string[];
  readonly minSizeBytes?: number;
  readonly maxSizeBytes?: number;
  readonly modifiedAfter?: string;
  readonly modifiedBefore?: string;
  readonly content?: {
    readonly query: string;
    readonly regex: boolean;
    readonly caseSensitive: boolean;
    readonly wholeWord: boolean;
  };
  readonly semantic?: {
    readonly query: string;
    /** "Find similar": the file whose own text is the query; `query` then only names it. */
    readonly similarTo?: Location;
    readonly libraryId: string;
    readonly scope: SemanticSearchScope;
    readonly enrolledRootIds: string[];
    /** Source identity for an exploratory similarity query, not a concept filter. */
    readonly selectedConcept?: { readonly vocabularyId: string; readonly conceptUri: string };
  };
  readonly concept?: {
    readonly vocabularyId: string;
    readonly conceptUri: string;
    readonly hierarchy: ConceptHierarchyScope;
    readonly libraryId: string;
    readonly enrolledRootIds: string[];
  };
  readonly gitStatuses: readonly SearchGitStatus[];
  readonly tags: readonly string[];
  readonly metadata: Readonly<Record<string, string>>;
}

export interface SavedSearch {
  readonly id: string;
  readonly name: string;
  readonly pinned: boolean;
  readonly query: SearchQuery;
}

export interface SearchProviderLimitation {
  readonly providerId: string;
  readonly unevaluatedPredicates: readonly SearchPredicateKind[];
}
