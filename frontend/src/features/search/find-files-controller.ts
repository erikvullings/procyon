import type { OperationClient } from '../../api/client/operation-client.ts';
import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import { t } from '../../i18n';
import type {
  EntrySummary,
  Location,
  PaneId,
  SavedSearch,
  SearchQuery,
  WorkspaceProjection,
} from '../../models';
import type { DocumentHubSettings } from '../../models/settings';
import { documentHubQuery } from './document-hub';
import type { FindFilesSearchParams } from './find-files-dialog';
import {
  type SearchPresentation,
  searchPresentation,
  withSkippedByIgnoreRules,
} from './search-presentation';

/** Context required by FindFilesController for state access and dependencies. */
/** The live values the find-files controller reads; read through `state()` at the moment of use. */
export interface FindFilesControllerState {
  // State getters
  readonly findFilesOpen: boolean;
  readonly findFilesRoot: Location | undefined;
  readonly findFilesSearchId: string | undefined;
  readonly findFilesError: string | undefined;
  readonly findFilesGeneration: number;
  readonly findFilesRootsByLocationUri: Map<string, Location>;
  readonly findFilesPresentationsByLocationUri: Map<string, SearchPresentation>;
  readonly findFilesParamsByLocationUri: Map<string, FindFilesSearchParams>;
  readonly findFilesQueriesByLocationUri: Map<string, SearchQuery>;
  // Dependencies
  readonly activeDirectory: { paneId: PaneId; location: Location } | undefined;
  readonly workspace: WorkspaceProjection | undefined;
  readonly client: OperationClient & WorkspaceClient;
  /** The document hub's current settings (task 0357). */
  readonly documentHubSettings: DocumentHubSettings;
}

export interface FindFilesControllerContext {
  state(): FindFilesControllerState;

  /** Captures a batch mode that arrived before startSearch resolved. */
  getSearchExecutionMode?(searchId: string): SearchPresentation['executionMode'] | undefined;
  getSearchSkippedByIgnoreRules?(searchId: string): number | undefined;

  // State setters
  setFindFilesOpen(open: boolean): void;
  setFindFilesRoot(root: Location | undefined): void;
  setFindFilesSearchId(searchId: string | undefined): void;
  setFindFilesTargetPane(searchId: string, paneId: PaneId): void;
  clearFindFilesTargetPane(searchId: string): void;
  setFindFilesSearchStartPending(pending: boolean): void;
  setFindFilesError(error: string | undefined): void;
  setFindFilesGeneration(generation: number): void;

  getPaneLocationUri(paneId: PaneId): string | undefined;
  redraw(): void;
  openTabAt(paneId: PaneId, location: Location, historyOrigin?: Location): void;
  /** Navigates a pane's active tab to `location` (used to leave a branch view). */
  navigateTo(paneId: PaneId, location: Location): void | Promise<void>;
  reportLimitations(message: string): void;
  /** Shows a short message to the person (a toast). */
  notify(message: string): void;
  /** Turns the hub's base path (`~` or a native path) into a location, `undefined` when it
   * cannot be resolved yet (for example the home folder is not known). */
  resolveHubRoot(path: string): Location | undefined;
}

/** Controller interface for find-files operations. */
export interface FindFilesController {
  /**
   * Opens the filename search dialog at the active directory,
   * or reopens at the previous search's root if a search location is active.
   */
  openFindFiles(): void;

  /**
   * Closes the search dialog and cancels any in-flight search.
   */
  closeFindFiles(): void;

  /**
   * Closes the search dialog without cancelling the search now displayed in the active pane.
   */
  dismissFindFiles(): void;

  /**
   * Starts (or restarts) a search rooted at the dialog's current directory.
   */
  startFindFilesSearch(params: FindFilesSearchParams): void;
  startSavedSearch(saved: SavedSearch, target: SavedSearchOpenTarget): void;
  /** Opens the virtual folder listing every entry carrying `color`, across directories
   * (task 0330). Like a smart folder it is a search result, so it restores with the workspace
   * and re-lists the current tags instead of snapshotting entries. */
  openTagFolder(tagId: string, label: string, target?: SavedSearchOpenTarget): void;
  /**
   * Ctrl+B: lists every file below the active folder in one flat list (a recursive search with
   * an empty name filter, task 0254); invoked again from that list, restores the folder.
   */
  toggleBranchView(): void;
  /** Files in the semantic library that read like this one (task 0306). */
  findSimilar(file: EntrySummary): void;
  /** Opens the document hub: the configured extensions below the base path, grouped by
   * extension (task 0357). */
  openDocumentHub(target?: SavedSearchOpenTarget): void;
  /** Whether `locationUri` is a document hub result list. */
  isDocumentHub(locationUri: string): boolean;
  /** Returns false while a refresh is building its replacement or if its pane has moved. */
  acceptDocumentHubBatch(searchId: string, complete: boolean, cancelled?: boolean): boolean;
  /** Starts the same request again, producing a fresh indexed/live result set. */
  refreshSearch(searchLocationUri: string, paneId: PaneId): void;

  /**
   * The active tab's current "show hidden files" setting, so a new search respects it.
   */
  activeShowHidden(paneId: PaneId): boolean;
}

export type SavedSearchOpenTarget = 'currentPane' | 'otherPane' | 'newTab';

export function searchQueryFromParams(
  root: Location,
  params: FindFilesSearchParams,
  showHidden: boolean,
  existing?: SearchQuery,
): SearchQuery {
  const mode = params.mode ?? (params.contentQuery === undefined ? 'name' : 'content');
  const name =
    params.filenameQuery.length === 0
      ? undefined
      : existing?.name?.pattern === params.filenameQuery
        ? existing.name
        : {
            pattern: params.filenameQuery,
            mode:
              params.filenameQuery.includes('*') || params.filenameQuery.includes('?')
                ? ('glob' as const)
                : ('substring' as const),
            caseSensitive: false,
          };
  const content =
    mode !== 'content' || params.contentQuery === undefined
      ? undefined
      : {
          query: params.contentQuery,
          regex: params.contentRegex,
          caseSensitive: params.contentCaseSensitive,
          wholeWord: params.contentWholeWord,
        };
  const selectedConcept =
    params.selectedConcept ??
    (params.semanticQuery === existing?.semantic?.query
      ? existing?.semantic?.selectedConcept
      : undefined);

  return {
    schemaVersion: 2,
    mode,
    scope:
      existing === undefined
        ? {
            locations: [root],
            recurse: params.recurse,
            showHidden,
            ...(params.respectIgnoreFiles === true ? { respectIgnoreFiles: true } : {}),
          }
        : {
            ...existing.scope,
            recurse: params.recurse,
            ...(params.respectIgnoreFiles === undefined
              ? {}
              : { respectIgnoreFiles: params.respectIgnoreFiles }),
          },
    ...(name === undefined ? {} : { name }),
    entryKinds: params.entryKinds ?? existing?.entryKinds ?? ['file'],
    mimeTypes: params.mimeTypes ?? [],
    ...(params.minSizeBytes === undefined ? {} : { minSizeBytes: params.minSizeBytes }),
    ...(params.maxSizeBytes === undefined ? {} : { maxSizeBytes: params.maxSizeBytes }),
    ...(params.modifiedAfter === undefined ? {} : { modifiedAfter: params.modifiedAfter }),
    ...(params.modifiedBefore === undefined ? {} : { modifiedBefore: params.modifiedBefore }),
    ...(content === undefined ? {} : { content }),
    ...(mode !== 'semantic' || params.semanticQuery === undefined
      ? {}
      : {
          semantic: {
            query: params.semanticQuery,
            libraryId: params.semanticLibraryId ?? existing?.semantic?.libraryId ?? 'active',
            scope: params.semanticScope ?? 'currentFolder',
            enrolledRootIds: existing?.semantic?.enrolledRootIds ?? [],
            ...(selectedConcept === undefined ? {} : { selectedConcept }),
          },
        }),
    gitStatuses: params.gitStatuses ?? existing?.gitStatuses ?? [],
    tags: params.tags ?? [],
    metadata: params.metadata ?? existing?.metadata ?? {},
  };
}

/**
 * Factory function to create a FindFilesController.
 */
export function createFindFilesController(
  context: FindFilesControllerContext,
): FindFilesController {
  const refreshGenerationBySearchId = new Map<string, number>();
  /** Result locations that are branch views rather than user-entered searches. */
  const branchLocationUris = new Set<string>();
  /** Result locations that are the document hub, grouped by extension (task 0357). */
  const hubLocationUris = new Set<string>();
  let latestHub: { key: string; location: Location; completed: boolean } | undefined;
  const hubRefreshes = new Map<
    string,
    { paneId: PaneId; locationUri: string; previousSearchId: string; generation: number }
  >();

  function hubKey(workspaceId: string, query: SearchQuery): string {
    return JSON.stringify([workspaceId, query]);
  }

  function runSearch(
    query: SearchQuery,
    params: FindFilesSearchParams,
    target: SavedSearchOpenTarget,
    refresh?: {
      readonly paneId: PaneId;
      readonly searchId: string;
      readonly locationUri: string;
    },
    presentationLabel?: string,
    branch = false,
    hub = false,
  ): void {
    const workspace = context.state().workspace;
    const root = query.scope.locations[0];
    if (workspace === undefined || root === undefined) return;
    const activePaneId =
      refresh?.paneId ?? context.state().activeDirectory?.paneId ?? workspace.activePaneId;
    if (activePaneId === undefined) return;
    const paneId =
      target === 'otherPane'
        ? (workspace.paneOrder.find((candidate) => candidate !== activePaneId) ?? activePaneId)
        : activePaneId;

    const previousSearchId = refresh?.searchId ?? context.state().findFilesSearchId;
    if (previousSearchId !== undefined) {
      context.clearFindFilesTargetPane(previousSearchId);
      void context
        .state()
        .client.cancelSearch(previousSearchId)
        .catch(() => undefined);
    }

    const nextGeneration =
      refresh === undefined
        ? context.state().findFilesGeneration + 1
        : (refreshGenerationBySearchId.get(refresh.searchId) ?? 0) + 1;
    if (refresh === undefined) {
      context.setFindFilesGeneration(nextGeneration);
      context.setFindFilesError(undefined);
      context.setFindFilesSearchId(undefined);
    } else {
      refreshGenerationBySearchId.set(refresh.searchId, nextGeneration);
    }

    context.setFindFilesSearchStartPending(true);
    void context
      .state()
      .client.startSearch({
        query: query.name?.pattern ?? '',
        roots: query.scope.locations,
        workspaceId: workspace.id,
        structuredQuery: query,
      })
      .then((result) => {
        const stale =
          refresh === undefined
            ? nextGeneration !== context.state().findFilesGeneration
            : nextGeneration !== refreshGenerationBySearchId.get(refresh.searchId) ||
              context.getPaneLocationUri(refresh.paneId) !== refresh.locationUri;
        if (stale) {
          context.setFindFilesSearchStartPending(false);
          void context
            .state()
            .client.cancelSearch(result.searchId)
            .catch(() => undefined);
          return;
        }
        context.state().findFilesRootsByLocationUri.set(result.location.uri, root);
        const executionMode =
          context.getSearchExecutionMode?.(result.searchId) ?? result.executionMode;
        context
          .state()
          .findFilesPresentationsByLocationUri.set(
            result.location.uri,
            withSkippedByIgnoreRules(
              searchPresentation(
                params,
                executionMode,
                presentationLabel,
                result.semanticResults,
                result.semanticCoverage,
                query,
              ),
              context.getSearchSkippedByIgnoreRules?.(result.searchId),
            ),
          );
        context.state().findFilesParamsByLocationUri.set(result.location.uri, params);
        context.state().findFilesQueriesByLocationUri.set(result.location.uri, query);
        if (branch) branchLocationUris.add(result.location.uri);
        if (hub) {
          hubLocationUris.add(result.location.uri);
          if (refresh === undefined) {
            latestHub = {
              key: hubKey(workspace.id, query),
              location: result.location,
              completed: false,
            };
          } else {
            hubRefreshes.set(result.searchId, {
              ...refresh,
              previousSearchId: refresh.searchId,
              generation: nextGeneration,
            });
          }
        }
        if (result.limitations.length > 0) {
          context.reportLimitations(
            result.limitations
              .map(
                ({ providerId, unevaluatedPredicates }) =>
                  `${providerId}: ${unevaluatedPredicates.join(', ')}`,
              )
              .join('; '),
          );
        }
        if (target === 'newTab') context.openTabAt(paneId, result.location, root);
        if (target !== 'newTab') context.setFindFilesTargetPane(result.searchId, paneId);
        if (refresh === undefined) context.setFindFilesSearchId(result.searchId);
        context.setFindFilesSearchStartPending(false);
        if (refresh === undefined) {
          context.setFindFilesOpen(false);
          context.setFindFilesRoot(undefined);
        }
        context.redraw();
      })
      .catch((error: unknown) => {
        const stale =
          refresh === undefined
            ? nextGeneration !== context.state().findFilesGeneration
            : nextGeneration !== refreshGenerationBySearchId.get(refresh.searchId) ||
              context.getPaneLocationUri(refresh.paneId) !== refresh.locationUri;
        context.setFindFilesSearchStartPending(false);
        if (stale) return;
        if (refresh === undefined) {
          const message = error instanceof Error ? error.message : t('search', 'unableToStart');
          context.setFindFilesError(message);
          // Only the dialog shows that error; a search started without it has to say so itself.
          if (!context.state().findFilesOpen) context.notify(message);
        }
        context.redraw();
      });
  }

  return {
    openFindFiles(): void {
      const active = context.state().activeDirectory;
      if (active === undefined) return;
      const root =
        context.state().findFilesRootsByLocationUri.get(active.location.uri) ?? active.location;
      context.setFindFilesRoot(root);
      context.setFindFilesOpen(true);
    },

    closeFindFiles(): void {
      const searchId = context.state().findFilesSearchId;
      if (searchId !== undefined) {
        void context
          .state()
          .client.cancelSearch(searchId)
          .catch(() => undefined);
      }
      context.setFindFilesGeneration(context.state().findFilesGeneration + 1);
      context.setFindFilesOpen(false);
      context.setFindFilesRoot(undefined);
      context.setFindFilesSearchId(undefined);
      context.setFindFilesError(undefined);
    },

    dismissFindFiles(): void {
      context.setFindFilesOpen(false);
      context.setFindFilesRoot(undefined);
      context.setFindFilesError(undefined);
    },

    startFindFilesSearch(params: FindFilesSearchParams): void {
      const root = context.state().findFilesRoot;
      const workspace = context.state().workspace;
      if (root === undefined || workspace === undefined) {
        context.setFindFilesError(t('search', 'unableToStart'));
        context.redraw();
        return;
      }
      const searchPaneId = context.state().activeDirectory?.paneId ?? workspace.activePaneId;
      runSearch(
        searchQueryFromParams(
          root,
          params,
          searchPaneId === undefined ? false : this.activeShowHidden(searchPaneId),
        ),
        params,
        params.selectedConcept === undefined ? 'currentPane' : 'newTab',
        undefined,
        params.conceptLabel === undefined
          ? undefined
          : t('search', 'relatedConcept', {
              concept: params.conceptLabel,
            }),
      );
    },

    openDocumentHub(target: SavedSearchOpenTarget = 'currentPane'): void {
      const settings = context.state().documentHubSettings;
      const roots = new Map<string, Location>();
      const unresolved: string[] = [];
      for (const path of settings.basePaths.length === 0 ? ['~'] : settings.basePaths) {
        const root = context.resolveHubRoot(path);
        if (root === undefined) {
          unresolved.push(path);
        } else {
          roots.set(JSON.stringify([root.providerId, root.uri]), root);
        }
      }
      if (unresolved.length > 0) {
        context.notify(t('search', 'documentHubRootUnknown', { path: unresolved.join(', ') }));
      }
      if (roots.size === 0) return;
      const paneId =
        context.state().activeDirectory?.paneId ?? context.state().workspace?.activePaneId;
      const query = documentHubQuery(settings, [...roots.values()]);
      const params: FindFilesSearchParams = {
        mode: 'name',
        filenameQuery: query.name?.pattern ?? '',
        contentRegex: false,
        contentCaseSensitive: false,
        contentWholeWord: false,
        recurse: true,
        entryKinds: ['file'],
        mimeTypes: [],
        gitStatuses: [],
        tags: [],
        metadata: {},
      };
      const workspace = context.state().workspace;
      if (workspace === undefined || paneId === undefined) return;
      if (
        target !== 'newTab' &&
        latestHub?.completed &&
        latestHub.key === hubKey(workspace.id, query)
      ) {
        const cached = latestHub.location;
        const destination =
          target === 'otherPane'
            ? (workspace.paneOrder.find((candidate) => candidate !== paneId) ?? paneId)
            : paneId;
        const reopen = async () => {
          if (context.getPaneLocationUri(destination) !== cached.uri) {
            await context.navigateTo(destination, cached);
          }
          if (context.getPaneLocationUri(destination) === cached.uri) {
            if (
              ![...hubRefreshes.values()].some(
                (refresh) => refresh.paneId === destination && refresh.locationUri === cached.uri,
              )
            ) {
              this.refreshSearch(cached.uri, destination);
            }
          }
        };
        void reopen();
        return;
      }
      runSearch(query, params, target, undefined, t('search', 'documentHubLabel'), false, true);
    },

    isDocumentHub(locationUri: string): boolean {
      return hubLocationUris.has(locationUri);
    },

    acceptDocumentHubBatch(searchId: string, complete: boolean, cancelled = false): boolean {
      const uri = `search://local/${searchId}`;
      const refresh = hubRefreshes.get(searchId);
      if (refresh !== undefined) {
        if (!complete) return false;
        hubRefreshes.delete(searchId);
        if (
          cancelled ||
          context.getPaneLocationUri(refresh.paneId) !== refresh.locationUri ||
          refreshGenerationBySearchId.get(refresh.previousSearchId) !== refresh.generation
        ) {
          context.clearFindFilesTargetPane(searchId);
          return false;
        }
        const workspace = context.state().workspace;
        const query = context.state().findFilesQueriesByLocationUri.get(uri);
        if (workspace !== undefined && query !== undefined) {
          latestHub = {
            key: hubKey(workspace.id, query),
            location: { providerId: 'search', uri },
            completed: true,
          };
        }
      } else if (complete && !cancelled && latestHub?.location.uri === uri) {
        latestHub.completed = true;
      }
      return true;
    },

    toggleBranchView(): void {
      const active = context.state().activeDirectory;
      if (active === undefined) return;
      const uri = active.location.uri;
      if (branchLocationUris.has(uri)) {
        const root = context.state().findFilesRootsByLocationUri.get(uri);
        if (root === undefined) return;
        const searchId = uri.slice('search://local/'.length);
        context.clearFindFilesTargetPane(searchId);
        void context
          .state()
          .client.cancelSearch(searchId)
          .catch(() => undefined);
        branchLocationUris.delete(uri);
        context.navigateTo(active.paneId, root);
        return;
      }
      // Only a real folder can be flattened; search results, the basket and the like cannot.
      if (uri.startsWith('search://') || active.location.providerId === 'basket') return;
      const params: FindFilesSearchParams = {
        mode: 'name',
        filenameQuery: '',
        contentRegex: false,
        contentCaseSensitive: false,
        contentWholeWord: false,
        recurse: true,
        entryKinds: ['file'],
        mimeTypes: [],
        gitStatuses: [],
        tags: [],
        metadata: {},
      };
      runSearch(
        searchQueryFromParams(active.location, params, this.activeShowHidden(active.paneId)),
        params,
        'currentPane',
        undefined,
        t('search', 'branchViewLabel'),
        true,
      );
    },

    openTagFolder(
      tagId: string,
      label: string,
      target: SavedSearchOpenTarget = 'currentPane',
    ): void {
      // The scope root only anchors the result list to a pane; a tag search ignores it.
      const root = context.state().activeDirectory?.location;
      if (root === undefined) return;
      const params: FindFilesSearchParams = {
        mode: 'tag',
        filenameQuery: '',
        contentRegex: false,
        contentCaseSensitive: false,
        contentWholeWord: false,
        recurse: true,
        entryKinds: ['file', 'directory', 'symlink'],
        mimeTypes: [],
        gitStatuses: [],
        tags: [tagId],
        metadata: {},
      };
      runSearch(searchQueryFromParams(root, params, false), params, target, undefined, label);
    },

    findSimilar(file: EntrySummary): void {
      const active = context.state().activeDirectory?.location;
      if (active === undefined) return;
      // From a result list, search from where that list was searched.
      const folder = context.state().findFilesRootsByLocationUri.get(active.uri) ?? active;
      const query: SearchQuery = {
        schemaVersion: 2,
        mode: 'semantic',
        scope: { locations: [folder], recurse: true, showHidden: false },
        entryKinds: ['file'],
        mimeTypes: [],
        semantic: {
          query: file.name,
          similarTo: file.location,
          libraryId: 'active',
          scope: 'entireLibrary',
          enrolledRootIds: [],
        },
        gitStatuses: [],
        tags: [],
        metadata: {},
      };
      runSearch(
        query,
        {
          mode: 'semantic',
          filenameQuery: '',
          contentRegex: false,
          contentCaseSensitive: false,
          contentWholeWord: false,
          recurse: true,
          semanticQuery: file.name,
          semanticScope: 'entireLibrary',
        },
        'currentPane',
        undefined,
        t('search', 'similarTo', { name: file.name }),
      );
    },

    startSavedSearch(saved: SavedSearch, target: SavedSearchOpenTarget): void {
      const name = saved.query.name?.pattern ?? '';
      runSearch(
        saved.query,
        {
          mode: saved.query.mode ?? (saved.query.content === undefined ? 'name' : 'content'),
          filenameQuery: name,
          contentRegex: saved.query.content?.regex ?? false,
          contentCaseSensitive: saved.query.content?.caseSensitive ?? false,
          contentWholeWord: saved.query.content?.wholeWord ?? false,
          recurse: saved.query.scope.recurse,
          respectIgnoreFiles: saved.query.scope.respectIgnoreFiles ?? false,
          entryKinds: saved.query.entryKinds,
          mimeTypes: saved.query.mimeTypes,
          gitStatuses: saved.query.gitStatuses,
          tags: saved.query.tags,
          metadata: saved.query.metadata,
          ...(saved.query.content === undefined ? {} : { contentQuery: saved.query.content.query }),
          ...(saved.query.semantic === undefined
            ? {}
            : {
                semanticQuery: saved.query.semantic.query,
                semanticLibraryId: saved.query.semantic.libraryId,
                semanticScope: saved.query.semantic.scope,
                ...(saved.query.semantic.selectedConcept === undefined
                  ? {}
                  : { selectedConcept: saved.query.semantic.selectedConcept }),
              }),
          ...(saved.query.minSizeBytes === undefined
            ? {}
            : { minSizeBytes: saved.query.minSizeBytes }),
          ...(saved.query.maxSizeBytes === undefined
            ? {}
            : { maxSizeBytes: saved.query.maxSizeBytes }),
          ...(saved.query.modifiedAfter === undefined
            ? {}
            : { modifiedAfter: saved.query.modifiedAfter }),
          ...(saved.query.modifiedBefore === undefined
            ? {}
            : { modifiedBefore: saved.query.modifiedBefore }),
        },
        target,
        undefined,
        saved.name,
      );
    },

    refreshSearch(searchLocationUri: string, paneId: PaneId): void {
      const query = context.state().findFilesQueriesByLocationUri.get(searchLocationUri);
      const params = context.state().findFilesParamsByLocationUri.get(searchLocationUri);
      if (query === undefined || params === undefined) return;
      const searchId = searchLocationUri.startsWith('search://local/')
        ? searchLocationUri.slice('search://local/'.length)
        : undefined;
      if (searchId === undefined || searchId.length === 0) return;
      runSearch(
        query,
        params,
        'currentPane',
        { paneId, searchId, locationUri: searchLocationUri },
        context.state().findFilesPresentationsByLocationUri.get(searchLocationUri)?.label,
        branchLocationUris.has(searchLocationUri),
        hubLocationUris.has(searchLocationUri),
      );
    },

    activeShowHidden(paneId: PaneId): boolean {
      const workspace = context.state().workspace;
      const pane = workspace?.panesById[paneId];
      const tab = pane === undefined ? undefined : pane.tabsById[pane.activeTabId];
      return tab?.view.showHidden ?? false;
    },
  };
}
