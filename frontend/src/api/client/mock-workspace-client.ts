import {
  decodeText,
  detectLineEnding,
  detectTextEncoding,
  type TextEncodingLabel,
} from '../../features/preview/text-encoding';
import { errorText } from '../../i18n';
import type {
  ArchiveCredentialRequest,
  ArchiveEdit,
  ArchiveSummaryRequest,
  ArchiveSummaryResult,
  AssignFileTagRequest,
  AttributeChangePreview,
  AttributeScope,
  BeginOneDriveAuthorizationResponse,
  CalculateFolderSizeRequest,
  CalculateFolderSizeResult,
  CompareDiskUsageScanRequest,
  Connection,
  ConnectionId,
  CreateConnectionRequest,
  CreateFaviconRequest,
  CreateFaviconResult,
  CreateFileTagRequest,
  CreateShareLinkRequest,
  CreateWorkspaceRequest,
  DeleteFileTagRequest,
  DeleteSavedDiskUsageScanRequest,
  DirectorySnapshot,
  DiscoverApplicationUninstallCandidatesRequest,
  DiscoverApplicationUninstallCandidatesResult,
  DiskUsageComparison,
  DocxPreview,
  DocxPreviewResource,
  DocxPreviewSessionRequest,
  EditableFile,
  EditableFileSave,
  EntryMetadata,
  EntryMetadataRequest,
  EntrySummary,
  FileRangeChunk,
  FileTag,
  FileTagsRequest,
  FileTagsResult,
  FinderTags,
  GeoConversionReport,
  GeocodeResponse,
  GeoDocument,
  GeoMessage,
  GeoMinify,
  GeoMinifyPreview,
  GeoReadOptions,
  GeoTargetFormat,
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
  ImageGpsEntry,
  ImageMetadata,
  ImageSummary,
  InspectAttributesResult,
  InspectSplitSetResult,
  ListDirectoryRequest,
  ListFileTagsResult,
  ListSavedDiskUsageScansRequest,
  ListSavedDiskUsageScansResult,
  LoadEditableFileRequest,
  Location,
  NavigateRequest,
  OneDriveAuthorizationAttempt,
  OneDriveDriveOptions,
  OpenDocxPreviewRequest,
  OpenPptxPreviewRequest,
  OpenSqliteViewRequest,
  OpenStructuredViewRequest,
  PhotoCulling,
  PptxPreview,
  PptxPreviewSessionRequest,
  PreviousVersionsRequest,
  PreviousVersionsResult,
  PreviousVersionTarget,
  QuerySqliteViewRequest,
  ReadDocxPreviewResourceRequest,
  ReadFileRangeRequest,
  ReadPptxPreviewPdfRequest,
  ReadStructuredJsonWindowRequest,
  ReadStructuredRowsRequest,
  RememberedArchivePasswordRequest,
  RemoveApplicationDockIconRequest,
  RemoveApplicationDockIconResult,
  ResolveArchiveEditRequest,
  ResolveMetadataTokensRequest,
  ResolveMetadataTokensResult,
  SaveDiskUsageScanRequest,
  SavedDiskUsageScan,
  SavedVersionCopy,
  SaveEditableFileRequest,
  ScanDiskUsageRequest,
  ScanDiskUsageResult,
  SearchInFileMatch,
  SearchInFileRequest,
  SearchInFileResult,
  SearchStructuredRowsRequest,
  SetDirectoryWatchesRequest,
  SetPaneActivityRequest,
  ShareLink,
  SpotlightComment,
  SqliteQueryResult,
  SqliteView,
  SqliteViewSessionRequest,
  SshConfigImportResult,
  SshConfigPreview,
  StructuredJsonWindow,
  StructuredRowSearch,
  StructuredRows,
  StructuredView,
  StructuredViewSessionRequest,
  StructuredViewStatus,
  SwitchGitBranchRequest,
  SwitchGitBranchResult,
  UpdateConnectionRequest,
  UpdateFileTagRequest,
  UpdateStructuredViewRequest,
  ValidateRenameBatchRequest,
  ValidateRenameBatchResult,
  WorkspaceCommand,
  WorkspaceId,
  WorkspaceProjection,
  WorkspaceSummary,
} from '../../models';
import { encodeDiskUsageTree } from '../../models';
import type { Operation } from '../../models/operation';
import type { ReadVideoSubtitleRequest, VideoDescription, VideoSegment } from '../../models/video';
import { desktopHostRequiredError } from '../fetch-mutator';
import type { HydrationOutcomeDto } from '../generated/models/hydrationOutcomeDto';
import type { UploadFileOptions } from './browser-transfer';
import type { MockContext } from './mock-context';
import { mockGisDocument, mockPlaces } from './mock-gis.ts';
import {
  mockGitDiscard,
  mockGitFileDiff,
  mockGitHistory,
  mockGitRepository,
  mockGitStage,
  mockGitStaged,
} from './mock-git';
import { mockPdf } from './mock-pdf-fixture';
import {
  createMockWorkspace,
  directories,
  evaluateMockConnectionStatus,
  fixtureEntry,
  MockClientError,
  RENDITION_MOCK_EXTENSIONS,
  RENDITION_MOCK_PNG,
  THUMBNAILABLE_MOCK_EXTENSIONS,
} from './mock-shared';
import { MockSqliteDatabase } from './mock-sqlite-database';
import type { ImageRenditionOptions, WorkspaceClient } from './workspace-client';

const tagKey = (location: Location): string => `${location.providerId}\0${location.uri}`;

export class MockWorkspaceClient implements WorkspaceClient {
  /** In-memory colour tags (task 0330), keyed by provider and URI. */
  private readonly finishedDiskUsageScans = new Map<string, ScanDiskUsageResult['root']>();
  private readonly savedDiskUsageScans: SavedDiskUsageScan[] = [];
  private readonly tags = new Map<string, { location: Location; ids: Set<string> }>();
  private readonly tagDefs = new Map<string, FileTag>();

  constructor(private readonly ctx: MockContext) {}

  cacheArchivePassword(_request: ArchiveCredentialRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('cacheArchivePassword', signal, () => undefined);
  }

  useRememberedArchivePassword(
    _request: RememberedArchivePasswordRequest,
    signal?: AbortSignal,
  ): Promise<boolean> {
    return this.ctx.perform('useRememberedArchivePassword', signal, () => false);
  }

  listArchiveEdits(signal?: AbortSignal): Promise<ArchiveEdit[]> {
    return this.ctx.perform('listArchiveEdits', signal, () => []);
  }

  resolveArchiveEdit(_request: ResolveArchiveEditRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('resolveArchiveEdit', signal, () => undefined);
  }

  getFileIcon(sampleLocationUri: string, signal?: AbortSignal): Promise<Uint8Array | undefined> {
    return this.ctx.perform('getFileIcon', signal, () => {
      const pathname = new URL(sampleLocationUri).pathname;
      const name = pathname.slice(pathname.lastIndexOf('/') + 1);
      const extension = name.includes('.')
        ? name.slice(name.lastIndexOf('.') + 1).toLowerCase()
        : '';
      if (!this.ctx.nativeIconExtensions.has(extension)) return undefined;
      return new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    });
  }

  getThumbnail(
    locationUri: string,
    _size: 'small' | 'medium' | 'large',
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    return this.ctx.perform('getThumbnail', signal, () => {
      const pathname = new URL(locationUri).pathname;
      const name = pathname.slice(pathname.lastIndexOf('/') + 1);
      const extension = name.includes('.')
        ? name.slice(name.lastIndexOf('.') + 1).toLowerCase()
        : '';
      if (!THUMBNAILABLE_MOCK_EXTENSIONS.has(extension)) return undefined;
      // JPEG magic bytes - just needs to look like an image, not decode as one.
      return new Uint8Array([0xff, 0xd8, 0xff, 0xe0]);
    });
  }

  getImageRendition(
    location: Location,
    _options: ImageRenditionOptions,
    signal?: AbortSignal,
  ): Promise<Uint8Array> {
    return this.ctx.perform('getImageRendition', signal, () => {
      const extension = location.uri.slice(location.uri.lastIndexOf('.') + 1).toLowerCase();
      if (!RENDITION_MOCK_EXTENSIONS.includes(extension)) {
        throw new MockClientError('notFound', 'no rendition for this file');
      }
      return Uint8Array.from(RENDITION_MOCK_PNG);
    });
  }

  clearThumbnailCache(signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('clearThumbnailCache', signal, () => undefined);
  }

  downloadEntry(_location: Location, signal?: AbortSignal): Promise<HydrationOutcomeDto> {
    // The mock has no placeholders: every entry is already on this device.
    return this.ctx.perform('downloadEntry', signal, () => ({ status: 'alreadyLocal' }));
  }

  freeLocalSpace(_location: Location, signal?: AbortSignal): Promise<void> {
    // The mock has no iCloud copies to free.
    return this.ctx.perform('freeLocalSpace', signal, () => undefined);
  }

  keepDownloaded(_location: Location, signal?: AbortSignal): Promise<void> {
    // The mock has no OneDrive files to keep.
    return this.ctx.perform('keepDownloaded', signal, () => undefined);
  }

  getFinderTags(locationUri: string, signal?: AbortSignal): Promise<FinderTags | undefined> {
    return this.ctx.perform(
      'getFinderTags',
      signal,
      () => this.ctx.finderTagsByUri.get(locationUri) ?? { tags: [] },
    );
  }

  setFinderTags(locationUri: string, tags: FinderTags, signal?: AbortSignal): Promise<FinderTags> {
    return this.ctx.perform('setFinderTags', signal, () => {
      const persisted = structuredClone(tags);
      this.ctx.finderTagsByUri.set(locationUri, persisted);
      return structuredClone(persisted);
    });
  }

  getSpotlightComment(
    locationUri: string,
    signal?: AbortSignal,
  ): Promise<SpotlightComment | undefined> {
    return this.ctx.perform(
      'getSpotlightComment',
      signal,
      () => this.ctx.spotlightCommentsByUri.get(locationUri) ?? { comment: null },
    );
  }

  setSpotlightComment(
    locationUri: string,
    comment: SpotlightComment,
    signal?: AbortSignal,
  ): Promise<SpotlightComment> {
    return this.ctx.perform('setSpotlightComment', signal, () => {
      const persisted = structuredClone(comment);
      this.ctx.spotlightCommentsByUri.set(locationUri, persisted);
      return structuredClone(persisted);
    });
  }

  listWorkspaces(signal?: AbortSignal): Promise<WorkspaceSummary[]> {
    return this.ctx.perform('listWorkspaces', signal, () =>
      [...this.ctx.workspaces.values()].map(({ id, name, revision, ephemeral }) => ({
        id,
        name,
        revision,
        ephemeral,
        updatedAt: '2026-01-01T00:00:00.000Z',
      })),
    );
  }

  createWorkspace(
    request: CreateWorkspaceRequest,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return this.ctx.perform('createWorkspace', signal, () => {
      this.ctx.workspaceSequence += 1;
      const workspace = createMockWorkspace(
        `mock-workspace-${this.ctx.workspaceSequence}`,
        request.name ?? 'Default',
      );
      this.ctx.workspaces.set(workspace.id, workspace);
      return structuredClone(workspace);
    });
  }

  startWorkspace(workspaceId?: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection> {
    return this.ctx.perform('startWorkspace', signal, () => {
      const existing = workspaceId === undefined ? undefined : this.ctx.workspaces.get(workspaceId);
      if (existing !== undefined) return structuredClone(existing);
      const [first] = this.ctx.workspaces.values();
      if (first !== undefined) return structuredClone(first);
      this.ctx.workspaceSequence += 1;
      const workspace = createMockWorkspace(
        `mock-workspace-${this.ctx.workspaceSequence}`,
        'Default',
      );
      this.ctx.workspaces.set(workspace.id, workspace);
      return structuredClone(workspace);
    });
  }

  getWorkspace(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection> {
    return this.ctx.perform('getWorkspace', signal, () => {
      const workspace = this.ctx.workspaces.get(workspaceId) ?? createMockWorkspace(workspaceId);
      this.ctx.workspaces.set(workspaceId, workspace);
      return structuredClone(workspace);
    });
  }

  renameWorkspace(
    workspaceId: WorkspaceId,
    name: string,
    expectedRevision: number,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return this.ctx.workspaceClient.dispatchWorkspaceCommand(
      { type: 'renameWorkspace', workspaceId, name, expectedRevision },
      signal,
    );
  }

  deleteWorkspace(
    workspaceId: WorkspaceId,
    expectedRevision?: number,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('deleteWorkspace', signal, () => {
      const workspace = this.ctx.workspaces.get(workspaceId);
      if (workspace !== undefined && expectedRevision !== undefined) {
        this.ctx.requireWorkspaceRevision(workspace, expectedRevision);
      }
      this.ctx.workspaces.delete(workspaceId);
      let changed = false;
      for (const root of this.ctx.semanticLibrary.roots) {
        const remaining = root.workspaceReferences.filter((id) => id !== workspaceId);
        if (remaining.length !== root.workspaceReferences.length) {
          root.workspaceReferences = remaining;
          changed = true;
        }
      }
      if (changed) this.ctx.advanceSemanticLibraryRevision();
    });
  }

  openWorkspace(workspaceId: WorkspaceId, signal?: AbortSignal): Promise<WorkspaceProjection> {
    return this.ctx.perform('openWorkspace', signal, () => {
      const workspace = this.ctx.workspaces.get(workspaceId) ?? createMockWorkspace(workspaceId);
      this.ctx.workspaces.set(workspaceId, workspace);
      return structuredClone(workspace);
    });
  }

  dispatchWorkspaceCommand(
    command: WorkspaceCommand,
    signal?: AbortSignal,
  ): Promise<WorkspaceProjection> {
    return this.ctx.perform('dispatchWorkspaceCommand', signal, () => {
      const current =
        this.ctx.workspaces.get(command.workspaceId) ?? createMockWorkspace(command.workspaceId);
      this.ctx.requireWorkspaceRevision(current, command.expectedRevision);
      let changed: WorkspaceProjection;
      switch (command.type) {
        case 'renameWorkspace':
          changed = { ...current, name: command.name, revision: current.revision + 1 };
          break;
        case 'setActivePane':
          changed = {
            ...current,
            activePaneId: command.paneId,
            revision: current.revision + 1,
          };
          break;
        case 'updateLayout':
          changed = { ...current, layout: command.layout, revision: current.revision + 1 };
          break;
        case 'updateOperationCentre':
          changed = {
            ...current,
            operationCentre: command.preferences,
            revision: current.revision + 1,
          };
          break;
        case 'addTab':
        case 'addTransientTab': {
          const pane = current.panesById[command.paneId];
          if (pane === undefined) {
            throw new MockClientError('paneNotFound', `No mock pane with id ${command.paneId}`);
          }
          this.ctx.tabSequence += 1;
          const tabId = `mock-tab-${this.ctx.tabSequence}`;
          const tab = {
            id: tabId,
            title: command.location.uri.split('/').at(-1) || command.location.uri,
            location: command.location,
            canNavigateBack: false,
            canNavigateForward: false,
            view: {
              sort: [],
              columns: [],
              showHidden: false,
              foldersFirst: true,
              quickFilter: null,
            },
          };
          changed = {
            ...current,
            revision: current.revision + 1,
            panesById: {
              ...current.panesById,
              [pane.id]: {
                ...pane,
                // Right of the active tab, like the backend.
                tabOrder: pane.tabOrder.flatMap((id) =>
                  id === pane.activeTabId ? [id, tabId] : [id],
                ),
                tabsById: { ...pane.tabsById, [tabId]: tab },
                activeTabId: tabId,
              },
            },
          };
          break;
        }
        case 'moveTab': {
          const source = current.panesById[command.sourcePaneId];
          const target = current.panesById[command.targetPaneId];
          const tab = source?.tabsById[command.tabId];
          if (source === undefined || target === undefined) {
            throw new MockClientError('paneNotFound', 'No mock source or target pane');
          }
          if (tab === undefined) {
            throw new MockClientError('tabNotFound', `No mock tab with id ${command.tabId}`);
          }
          const sourceOrder = source.tabOrder.filter((tabId) => tabId !== command.tabId);
          const sourceTabs = { ...source.tabsById };
          delete sourceTabs[command.tabId];
          let sourceActiveTabId = source.activeTabId;
          if (source.id !== target.id && sourceOrder.length === 0) {
            this.ctx.tabSequence += 1;
            const replacementId = `mock-tab-${this.ctx.tabSequence}`;
            sourceOrder.push(replacementId);
            sourceTabs[replacementId] = {
              id: replacementId,
              title: 'Mock files',
              location: { providerId: 'file', uri: 'mock:///' },
              canNavigateBack: false,
              canNavigateForward: false,
              view: {
                sort: [],
                columns: [],
                showHidden: false,
                foldersFirst: true,
                quickFilter: null,
              },
            };
            sourceActiveTabId = replacementId;
          } else if (source.id !== target.id && source.activeTabId === command.tabId) {
            sourceActiveTabId = sourceOrder[0] ?? source.activeTabId;
          }
          const targetOrder =
            source.id === target.id
              ? sourceOrder
              : target.tabOrder.filter((tabId) => tabId !== command.tabId);
          targetOrder.splice(Math.min(command.targetIndex, targetOrder.length), 0, command.tabId);
          changed = {
            ...current,
            activePaneId: source.id === target.id ? current.activePaneId : target.id,
            revision: current.revision + 1,
            panesById: {
              ...current.panesById,
              [source.id]: {
                ...source,
                tabOrder: source.id === target.id ? targetOrder : sourceOrder,
                tabsById: source.id === target.id ? source.tabsById : sourceTabs,
                activeTabId: sourceActiveTabId,
              },
              ...(source.id === target.id
                ? {}
                : {
                    [target.id]: {
                      ...target,
                      tabOrder: targetOrder,
                      tabsById: { ...target.tabsById, [command.tabId]: tab },
                      activeTabId: command.tabId,
                    },
                  }),
            },
          };
          break;
        }
        case 'closeTab':
        case 'activateTab':
        case 'navigateTab':
        case 'updateView': {
          const pane = current.panesById[command.paneId];
          if (pane === undefined) {
            throw new MockClientError('paneNotFound', `No mock pane with id ${command.paneId}`);
          }
          if (command.type === 'closeTab') {
            const tabsById = { ...pane.tabsById };
            delete tabsById[command.tabId];
            const tabOrder = pane.tabOrder.filter((tabId) => tabId !== command.tabId);
            changed = {
              ...current,
              revision: current.revision + 1,
              panesById: {
                ...current.panesById,
                [pane.id]: {
                  ...pane,
                  tabOrder,
                  tabsById,
                  activeTabId: tabOrder[0] ?? pane.activeTabId,
                },
              },
            };
            break;
          }
          const tab = pane.tabsById[command.tabId];
          if (tab === undefined) {
            throw new MockClientError('tabNotFound', `No mock tab with id ${command.tabId}`);
          }
          const historyKey = `${current.id}:${pane.id}:${tab.id}`;
          const history = this.ctx.navigationHistory.get(historyKey) ?? { back: [], forward: [] };
          let navigatedLocation = tab.location;
          if (command.type === 'navigateTab') {
            if (command.navigationMode === 'push' && command.location != null) {
              if (command.location.uri !== tab.location.uri) {
                history.back.push(tab.location);
              }
              history.forward = [];
              navigatedLocation = command.location;
            } else if (command.navigationMode === 'back') {
              const target = history.back.pop();
              if (target !== undefined) {
                history.forward.push(tab.location);
                navigatedLocation = target;
              }
            } else if (command.navigationMode === 'forward') {
              const target = history.forward.pop();
              if (target !== undefined) {
                history.back.push(tab.location);
                navigatedLocation = target;
              }
            } else if (command.navigationMode === 'refresh' && command.location != null) {
              navigatedLocation = command.location;
            }
            this.ctx.navigationHistory.set(historyKey, history);
          }
          const nextTab =
            command.type === 'navigateTab'
              ? {
                  ...tab,
                  location: navigatedLocation,
                  canNavigateBack: history.back.length > 0,
                  canNavigateForward: history.forward.length > 0,
                }
              : command.type === 'updateView'
                ? {
                    ...tab,
                    view: {
                      ...tab.view,
                      ...Object.fromEntries(
                        Object.entries(command.patch).filter(
                          ([key, value]) => key !== 'quickFilter' && value !== null,
                        ),
                      ),
                      ...(command.patch.quickFilter === undefined
                        ? {}
                        : {
                            quickFilter:
                              command.patch.quickFilter === null ||
                              command.patch.quickFilter.type === 'clear'
                                ? null
                                : command.patch.quickFilter.filter,
                          }),
                    },
                  }
                : tab;
          changed = {
            ...current,
            revision: current.revision + 1,
            panesById: {
              ...current.panesById,
              [pane.id]: {
                ...pane,
                activeTabId: command.type === 'activateTab' ? command.tabId : pane.activeTabId,
                tabsById: { ...pane.tabsById, [tab.id]: nextTab },
              },
            },
          };
          break;
        }
      }
      this.ctx.workspaces.set(changed.id, changed);
      return structuredClone(changed);
    });
  }

  navigatePane(request: NavigateRequest, signal?: AbortSignal): Promise<DirectorySnapshot> {
    return this.ctx.directorySnapshot(request, signal, 'navigatePane');
  }

  listDirectory(request: ListDirectoryRequest, signal?: AbortSignal): Promise<DirectorySnapshot> {
    return this.ctx.directorySnapshot(request, signal, 'listDirectory');
  }

  listDirectoryChildren(
    location: Location,
    showHidden: boolean,
    signal?: AbortSignal,
  ): Promise<readonly EntrySummary[]> {
    return this.ctx.perform('listDirectoryChildren', signal, () => {
      // `mock:///large/10000` lists that many subfolders, for trying the tree at scale.
      const generated = this.ctx.generatedSize(location.uri);
      if (generated !== undefined) {
        return Array.from({ length: generated }, (_, index) =>
          fixtureEntry(location.uri, {
            name: `folder-${index.toString().padStart(7, '0')}`,
            kind: 'directory',
          }),
        );
      }
      const fixtures = directories[location.uri] ?? [];
      return fixtures
        .map((fixture) => fixtureEntry(location.uri, fixture))
        .filter((entry) => entry.kind === 'directory' && (showHidden || !entry.hidden));
    });
  }

  getEntryMetadata(request: EntryMetadataRequest, signal?: AbortSignal): Promise<EntryMetadata> {
    return this.ctx.perform('getEntryMetadata', signal, () => {
      if (request.verifyIdentity) {
        const actual = Object.entries(directories)
          .flatMap(([parent, fixtures]) => fixtures.map((fixture) => fixtureEntry(parent, fixture)))
          .find((entry) => entry.location.uri === request.location.uri);
        if (actual === undefined) throw new MockClientError('notFound', 'Entry no longer exists.');
        if (actual.id !== request.entryId) {
          throw new MockClientError('invalidRequest', 'Entry identity changed.', {
            reason: 'entryIdentityChanged',
          });
        }
        if (
          (request.expectedSize !== undefined && actual.size !== request.expectedSize) ||
          (request.expectedModifiedAt !== undefined &&
            actual.modifiedAt !== request.expectedModifiedAt)
        ) {
          throw new MockClientError('invalidRequest', 'Entry metadata changed.', {
            reason: 'entryMetadataChanged',
          });
        }
      }
      return {
        entryId: request.entryId,
        permissions: { readable: true, writable: true, executable: false },
        ownership: { owner: 'mock-user', group: 'mock-group' },
        extendedAttributes: {},
        checksums: {},
        pluginFields: {},
      };
    });
  }

  setDirectoryWatches(request: SetDirectoryWatchesRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('setDirectoryWatches', signal, () => {
      this.ctx.directoryWatches.set(request.workspaceId, [...request.locations]);
    });
  }

  setPaneActivity(_request: SetPaneActivityRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('setPaneActivity', signal, () => undefined);
  }

  previewGeoConversion(
    locations: readonly Location[],
    format: GeoTargetFormat,
    _csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<GeoConversionReport[]> {
    return this.ctx.perform('previewGeoConversion', signal, () =>
      locations.map((location) => ({
        location,
        outputName: `converted.${format}`,
        notes:
          format === 'gpx'
            ? [{ code: 'polygonsNotInGpx', message: 'Polygons cannot be stored in GPX.' }]
            : [],
      })),
    );
  }

  previewGeoMinify(
    _location: Location,
    minify: GeoMinify,
    signal?: AbortSignal,
  ): Promise<GeoMinifyPreview> {
    return this.ctx.perform('previewGeoMinify', signal, () => ({
      originalBytes: 1000,
      minifiedBytes: minify.precision === undefined ? 900 : 400,
      featuresBefore: 1,
      featuresAfter: 1,
      positionsBefore: 10,
      positionsAfter: 5,
      distanceBeforeMeters: 1000,
      distanceAfterMeters: 990,
      notes: [],
    }));
  }

  convertGeoText(
    text: string,
    format: GeoTargetFormat,
    _csvWkt: boolean,
    signal?: AbortSignal,
  ): Promise<{ content: string; extension: string; notes: GeoMessage[] }> {
    return this.ctx.perform('convertGeoText', signal, () => ({
      content: text,
      extension: format,
      notes: [],
    }));
  }

  parseGeoText(text: string, signal?: AbortSignal): Promise<GeoDocument> {
    return this.ctx.perform('parseGeoText', signal, () => {
      const empty = { type: 'FeatureCollection' as const, features: [] };
      try {
        const value = JSON.parse(text) as { type?: string; features?: unknown[] };
        const features = (
          value.type === 'FeatureCollection' ? (value.features ?? []) : [value]
        ) as GeoJSON.Feature[];
        return {
          format: 'geojson',
          collection: { type: 'FeatureCollection' as const, features },
          totalFeatures: features.length,
          displayedFeatures: features.length,
          truncated: false,
          warnings: [],
          skipped: [],
        };
      } catch (error) {
        return {
          format: 'geojson',
          collection: empty,
          totalFeatures: 0,
          displayedFeatures: 0,
          truncated: false,
          warnings: [],
          skipped: [],
          error: {
            code: 'jsonSyntax',
            message: errorText(error),
            params: { line: '1', column: '1', detail: errorText(error) },
          },
        };
      }
    });
  }

  geocodePlaces(query: string, signal?: AbortSignal): Promise<GeocodeResponse> {
    return this.ctx.perform('geocodePlaces', signal, () => mockPlaces(query));
  }

  readGeoFile(
    location: Location,
    signal?: AbortSignal,
    options?: GeoReadOptions,
  ): Promise<GeoDocument> {
    const gis = mockGisDocument(location, options);
    if (gis !== undefined) return this.ctx.perform('readGeoFile', signal, () => gis);
    return this.ctx.perform('readGeoFile', signal, () => ({
      format: 'geojson',
      collection: {
        type: 'FeatureCollection',
        features: [
          {
            type: 'Feature',
            geometry: { type: 'Point', coordinates: [4.9, 52.37] },
            properties: { name: 'Amsterdam' },
          },
        ],
      },
      totalFeatures: 1,
      displayedFeatures: 1,
      truncated: false,
      bounds: [4.9, 52.37, 4.9, 52.37],
      warnings: [],
      skipped: [],
    }));
  }

  readImageGps(locations: readonly Location[], signal?: AbortSignal): Promise<ImageGpsEntry[]> {
    // Deterministic fake: every second image is geotagged around Amsterdam.
    return this.ctx.perform('readImageGps', signal, () =>
      locations.map((location, index) =>
        index % 2 === 0
          ? { location, gps: { latitude: 52.37 + index * 0.001, longitude: 4.89 + index * 0.001 } }
          : { location },
      ),
    );
  }

  readPhotoCulling(locations: readonly Location[], signal?: AbortSignal): Promise<PhotoCulling[]> {
    return this.ctx.perform('readPhotoCulling', signal, () =>
      locations.map(
        (location) =>
          this.ctx.photoCulling.get(location.uri) ?? {
            location,
            rating: 0,
            flag: 'none' as const,
            label: 'none' as const,
          },
      ),
    );
  }

  readImageSummaries(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<ImageSummary[]> {
    // Deterministic fakes: a 4000x3000 24-bit photo from a fictional camera, a track, or a clip.
    return this.ctx.perform('readImageSummaries', signal, () =>
      locations.map((location) => {
        const extension = location.uri.split('.').pop()?.toLowerCase() ?? '';
        if (['mp3', 'flac', 'm4a', 'wav', 'ogg'].includes(extension)) {
          return {
            location,
            title: 'So What',
            artist: 'Miles Davis',
            album: 'Kind of Blue',
            genre: 'Jazz',
            year: 1959,
            trackNumber: 1,
            durationSeconds: 562,
            bitrateKbps: 935,
            sampleRateHz: 44_100,
            audioFormat: extension,
          };
        }
        if (['mp4', 'mov', 'm4v'].includes(extension)) {
          return {
            location,
            width: 1920,
            height: 1080,
            durationSeconds: 61,
            frameRate: 29.97,
            videoCodec: 'H264',
          };
        }
        return {
          location,
          width: 4000,
          height: 3000,
          bitDepth: 24,
          takenAt: '2024-03-05T14:07:09',
          camera: 'ACME Cam 9000',
          aperture: 2.8,
          shutterSeconds: 0.004,
          iso: 400,
          focalLengthMm: 35,
        };
      }),
    );
  }

  inspectAttributes(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectAttributesResult> {
    return this.ctx.perform('inspectAttributes', signal, () => ({
      support: { mode: true, ownership: true, windowsAttributes: false },
      entries: locations.map((location) => ({
        location,
        kind: 'file' as const,
        attributes: { mode: 0o644, uid: 501, gid: 20 },
      })),
    }));
  }

  inspectSplitSet(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<InspectSplitSetResult> {
    return this.ctx.perform('inspectSplitSet', signal, () => {
      const names = locations.map(
        (location) => decodeURIComponent(location.uri).split('/').pop() ?? '',
      );
      const base = (names[0] ?? '').replace(/\.\d{3,}$/, '');
      if (names.length === 0 || base === names[0]) {
        return {
          outputName: base,
          parts: [],
          totalSize: 0,
          hasManifest: false,
          error: `${names[0] ?? ''} is not a numbered part (.001, .002, ...)`,
          errorCode: 'splitNotAPart',
          errorParams: { name: names[0] ?? '' },
        };
      }
      const parts = [1, 2, 3].map((index) => ({
        name: `${base}.${String(index).padStart(3, '0')}`,
        size: 1_048_576,
      }));
      return { outputName: base, parts, totalSize: 3 * 1_048_576, hasManifest: true };
    });
  }

  previewAttributeChange(
    locations: readonly Location[],
    recursive: boolean,
    scope: AttributeScope,
    signal?: AbortSignal,
  ): Promise<AttributeChangePreview> {
    return this.ctx.perform('previewAttributeChange', signal, () => {
      const folders = recursive && scope !== 'filesOnly' ? locations.length * 3 : 0;
      const files = scope === 'foldersOnly' ? 0 : locations.length * (recursive ? 12 : 1);
      return { total: files + folders, files, folders, skippedSymlinks: 0, truncated: false };
    });
  }

  readImageMetadata(_location: Location, signal?: AbortSignal): Promise<ImageMetadata> {
    return this.ctx.perform('readImageMetadata', signal, () => ({
      format: 'JPEG',
      supported: true,
      editableFields: [
        'dateTaken',
        'gps',
        'description',
        'copyright',
        'author',
        'orientation',
        'title',
        'keywords',
        'rating',
      ],
      groups: [
        {
          namespace: 'EXIF',
          tags: [
            { name: 'Make', value: 'Mock Camera Co.' },
            { name: 'Model', value: 'Mock 9000' },
          ],
        },
      ],
    }));
  }

  resolveMetadataTokens(
    request: ResolveMetadataTokensRequest,
    signal?: AbortSignal,
  ): Promise<ResolveMetadataTokensResult> {
    return this.ctx.perform('resolveMetadataTokens', signal, () => {
      const known = new Set(['artist', 'album', 'title', 'track', 'year']);
      const unknownTokens = request.tokens.filter(
        (token) => !known.has(token) && !token.startsWith('exif:'),
      );
      return {
        entries: request.locations.map((location, index) => ({
          location,
          values: Object.fromEntries(
            request.tokens
              .filter((token) => known.has(token))
              .map((token) => [
                token,
                token === 'track' ? String(index + 1).padStart(2, '0') : `Mock ${token}`,
              ]),
          ),
        })),
        unknownTokens,
      };
    });
  }

  mapTileUrlTemplate(): Promise<string> {
    // A flat grey tile: the mock runtime has no backend to proxy a provider.
    return Promise.resolve(
      'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mO89OLFfwAJVwP8GZfV0AAAAABJRU5ErkJggg==',
    );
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

  describeVideo(_location: Location, signal?: AbortSignal): Promise<VideoDescription> {
    return this.ctx.perform('readFileRange', signal, () => ({
      remuxable: false,
      durationSeconds: 0,
      fragmentStarts: [],
      tracks: [],
      subtitles: [],
    }));
  }

  readVideoSubtitle(_request: ReadVideoSubtitleRequest, signal?: AbortSignal): Promise<string> {
    return this.ctx.perform('readFileRange', signal, () => 'WEBVTT\n');
  }

  readVideoSegment(
    _location: Location,
    _segment: VideoSegment,
    signal?: AbortSignal,
  ): Promise<ArrayBuffer> {
    return this.ctx.perform('readFileRange', signal, () => new ArrayBuffer(0));
  }

  mediaUrl(location: Location, signal?: AbortSignal): Promise<string> {
    return this.ctx.perform('readFileRange', signal, () => {
      const bytes = this.ctx.fileContentFor(location.uri);
      if (typeof URL.createObjectURL === 'function') {
        return URL.createObjectURL(new Blob([bytes as BlobPart]));
      }
      let binary = '';
      for (const byte of bytes) binary += String.fromCharCode(byte);
      return `data:application/octet-stream;base64,${btoa(binary)}`;
    });
  }

  readFileRange(request: ReadFileRangeRequest, signal?: AbortSignal): Promise<FileRangeChunk> {
    return this.ctx.perform('readFileRange', signal, () => {
      if (request.length <= 0) {
        throw new MockClientError('invalidRequest', 'length must be a positive number of bytes', {
          reason: 'invalidRangeLength',
          maxBytes: 1_048_576,
        });
      }
      // The viewer needs real pages; search keeps the mock's text for the same file.
      const bytes = request.location.uri.endsWith('.pdf')
        ? mockPdf(12)
        : this.ctx.fileContentFor(request.location.uri);
      const end = Math.min(bytes.length, request.offset + request.length);
      const slice = bytes.slice(request.offset, Math.max(request.offset, end));
      return {
        data: Array.from(slice),
        offset: request.offset,
        length: slice.length,
        eof: end >= bytes.length,
        ...(request.offset === 0 ? { probablyBinary: false } : {}),
      };
    });
  }

  openDocxPreview(request: OpenDocxPreviewRequest, signal?: AbortSignal): Promise<DocxPreview> {
    return this.ctx.perform('openDocxPreview', signal, () => {
      const sessionId = crypto.randomUUID();
      const resourceId = crypto.randomUUID();
      this.ctx.docxSessions.set(
        sessionId,
        new Map([
          [
            resourceId,
            {
              data: [137, 80, 78, 71, 13, 10, 26, 10],
              mediaType: 'image/png',
            },
          ],
        ]),
      );
      return {
        sessionId,
        sourceRevision: `mock:${request.location.uri}`,
        sourceBytes: 1024,
        html: '<h1>Mock document</h1><p>Content-oriented DOCX preview.</p><img src="media/image1.png" alt="Mock image">',
        resources: [
          {
            resourceId,
            source: 'media/image1.png',
            mediaType: 'image/png',
            byteLength: 8,
          },
        ],
        omittedFeatures: ['exact pagination', 'floating objects', 'headers and footers'],
      };
    });
  }

  readDocxPreviewResource(
    request: ReadDocxPreviewResourceRequest,
    signal?: AbortSignal,
  ): Promise<DocxPreviewResource> {
    return this.ctx.perform('readDocxPreviewResource', signal, () => {
      const resource = this.ctx.docxSessions.get(request.sessionId)?.get(request.resourceId);
      if (resource === undefined) {
        throw new MockClientError('notFound', 'DOCX preview resource not found');
      }
      return structuredClone(resource);
    });
  }

  closeDocxPreview(request: DocxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('closeDocxPreview', signal, () => {
      if (!this.ctx.docxSessions.delete(request.sessionId)) {
        throw new MockClientError('notFound', 'DOCX preview session not found');
      }
    });
  }

  openPptxPreview(request: OpenPptxPreviewRequest, signal?: AbortSignal): Promise<PptxPreview> {
    return this.ctx.perform('openPptxPreview', signal, () => {
      const sessionId = crypto.randomUUID();
      const firstPagePdf = new TextEncoder().encode(
        '%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n' +
          '2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n' +
          '3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R>>endobj\n' +
          '4 0 obj<</Length 0>>stream\nendstream\nendobj\ntrailer<</Root 1 0 R>>\n%%EOF\n',
      );
      const fullDeckPdf = new TextEncoder().encode(
        '%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n' +
          '2 0 obj<</Type/Pages/Kids[3 0 R 5 0 R 6 0 R]/Count 3>>endobj\n' +
          '3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\n' +
          '5 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\n' +
          '6 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\n' +
          'trailer<</Root 1 0 R>>\n%%EOF\n',
      );
      this.ctx.pptxSessions.set(sessionId, fullDeckPdf);
      return {
        sessionId,
        sourceRevision: `mock:${request.location.uri}`,
        sourceBytes: 2048,
        slideCount: 3,
        firstPagePdf: Array.from(firstPagePdf),
      };
    });
  }

  async readPptxPreviewPdf(
    request: ReadPptxPreviewPdfRequest,
    signal?: AbortSignal,
  ): Promise<FileRangeChunk> {
    // The real backend converts the full deck in the background; the first-page slide shows
    // immediately and the converting indicator above it stays visible until this resolves. A
    // short delay keeps that state observable in the in-process mock (pnpm dev).
    await new Promise((resolve) => setTimeout(resolve, 700));
    return this.ctx.perform('readPptxPreviewPdf', signal, () => {
      if (request.length <= 0) {
        throw new MockClientError('invalidRequest', 'length must be a positive number of bytes', {
          reason: 'invalidRangeLength',
          maxBytes: 1_048_576,
        });
      }
      const pdf = this.ctx.pptxSessions.get(request.sessionId);
      if (pdf === undefined) {
        throw new MockClientError('notFound', 'PPTX preview session not found');
      }
      const end = Math.min(pdf.length, request.offset + request.length);
      const slice = pdf.slice(request.offset, Math.max(request.offset, end));
      return {
        data: Array.from(slice),
        offset: request.offset,
        length: slice.length,
        eof: end >= pdf.length,
        ...(request.offset === 0 ? { probablyBinary: true } : {}),
      };
    });
  }

  closePptxPreview(request: PptxPreviewSessionRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('closePptxPreview', signal, () => {
      if (!this.ctx.pptxSessions.delete(request.sessionId)) {
        throw new MockClientError('notFound', 'PPTX preview session not found');
      }
    });
  }

  openStructuredView(
    request: OpenStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    return this.ctx.perform('readFileRange', signal, () => {
      const sessionId = crypto.randomUUID();
      const delimiter = request.delimiter ?? (request.format === 'tsv' ? '\t' : ',');
      this.ctx.structuredSessions.set(sessionId, {
        uri: request.location.uri,
        format: request.format,
        delimiter,
        headerMode: request.headerMode ?? 'auto',
        selectedSheet: 'Summary',
      });
      return this.ctx.mockStructuredView(sessionId);
    });
  }

  getStructuredViewStatus(
    request: StructuredViewSessionRequest,
    signal?: AbortSignal,
  ): Promise<StructuredViewStatus> {
    return this.ctx.perform('readFileRange', signal, () => {
      const view = this.ctx.mockStructuredView(request.sessionId);
      return {
        indexedBytes: view.sourceBytes,
        indexedRows: view.indexedRows,
        totalRows: view.totalRows ?? null,
        indexingComplete: true,
      };
    });
  }

  updateStructuredView(
    request: UpdateStructuredViewRequest,
    signal?: AbortSignal,
  ): Promise<StructuredView> {
    return this.ctx.perform('readFileRange', signal, () => {
      const session = this.ctx.structuredSession(request.sessionId);
      if (request.delimiter != null) session.delimiter = request.delimiter;
      if (request.headerMode != null) session.headerMode = request.headerMode;
      if (request.selectedSheet != null) session.selectedSheet = request.selectedSheet;
      return this.ctx.mockStructuredView(request.sessionId);
    });
  }

  readStructuredRows(
    request: ReadStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRows> {
    return this.ctx.perform('readFileRange', signal, () => {
      const view = this.ctx.mockStructuredView(request.sessionId);
      return {
        rows: view.rows.slice(request.startRow, request.startRow + request.count),
        indexedRows: view.indexedRows,
        totalRows: view.totalRows ?? null,
        indexingComplete: true,
      };
    });
  }

  readStructuredJsonWindow(
    request: ReadStructuredJsonWindowRequest,
    signal?: AbortSignal,
  ): Promise<StructuredJsonWindow> {
    return this.ctx.perform('readFileRange', signal, () => {
      const session = this.ctx.structuredSession(request.sessionId);
      const bytes = this.ctx.fileContentFor(session.uri);
      const data = bytes.slice(request.offset, request.offset + request.length);
      return {
        data: Array.from(data),
        offset: request.offset,
        eof: request.offset + data.length >= bytes.length,
        tokens: [],
      };
    });
  }

  searchStructuredRows(
    request: SearchStructuredRowsRequest,
    signal?: AbortSignal,
  ): Promise<StructuredRowSearch> {
    return this.ctx.perform('readFileRange', signal, () => {
      const rows = this.ctx.mockStructuredView(request.sessionId).rows;
      const matches = rows
        .slice(request.cursor)
        .filter((row) =>
          row.cells.some((cell) => cell.toLowerCase().includes(request.query.toLowerCase())),
        )
        .slice(0, request.limit);
      const last = matches.at(-1)?.index;
      return {
        matches,
        nextCursor: last === undefined || last + 1 >= rows.length ? null : last + 1,
        indexingComplete: true,
      };
    });
  }

  closeStructuredView(request: StructuredViewSessionRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('readFileRange', signal, () => {
      if (!this.ctx.structuredSessions.delete(request.sessionId)) {
        throw new MockClientError('notFound', 'structured viewer session not found');
      }
    });
  }

  openSqliteView(request: OpenSqliteViewRequest, signal?: AbortSignal): Promise<SqliteView> {
    return this.ctx.perform('readFileRange', signal, () => {
      const sessionId = crypto.randomUUID();
      const database = new MockSqliteDatabase();
      this.ctx.sqliteSessions.set(sessionId, database);
      return {
        sessionId,
        sourceBytes: this.ctx.fileContentFor(request.location.uri).length,
        sqliteVersion: 'mock',
        objects: [...database.objects],
      };
    });
  }

  querySqliteView(
    request: QuerySqliteViewRequest,
    signal?: AbortSignal,
  ): Promise<SqliteQueryResult> {
    return this.ctx.perform('readFileRange', signal, () => {
      const database = this.ctx.sqliteSessions.get(request.sessionId);
      if (database === undefined) {
        throw new MockClientError('notFound', 'SQLite viewer session not found');
      }
      try {
        return database.query(request.source, request.offset ?? 0, request.limit);
      } catch (error) {
        throw new MockClientError(
          'invalidRequest',
          error instanceof Error ? error.message : 'query failed',
        );
      }
    });
  }

  closeSqliteView(request: SqliteViewSessionRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('readFileRange', signal, () => {
      if (!this.ctx.sqliteSessions.delete(request.sessionId)) {
        throw new MockClientError('notFound', 'SQLite viewer session not found');
      }
    });
  }

  loadEditableFile(request: LoadEditableFileRequest, signal?: AbortSignal): Promise<EditableFile> {
    return this.ctx.perform('readFileRange', signal, () => {
      const bytes = this.ctx.fileContentFor(request.location.uri);
      const detected = detectTextEncoding(bytes);
      const label = (request.encoding as TextEncodingLabel | undefined) ?? detected.label;
      const decoded = decodeText(bytes, {
        label,
        bomLength: detected.label === label ? detected.bomLength : 0,
      });
      return {
        content: decoded.replace(/\r\n?/g, '\n'),
        revision: String(bytes.length),
        size: bytes.length,
        encoding: label,
        lineEnding:
          ({ crlf: 'crlf', cr: 'cr' } as const)[detectLineEnding(decoded) as 'crlf' | 'cr'] ?? 'lf',
        byteOrderMark: detected.bomLength > 0 && detected.label === label,
      };
    });
  }

  calculate(expression: string, signal?: AbortSignal): Promise<string> {
    // The mock has no calculator; it echoes what it was asked.
    return this.ctx.perform('calculate', signal, () => expression);
  }

  createFavicon(request: CreateFaviconRequest, signal?: AbortSignal): Promise<CreateFaviconResult> {
    return this.ctx.perform('createFavicon', signal, () => {
      // The mock draws nothing; it only remembers which folder it wrote.
      const base = request.folder.uri.replace(/\/+$/u, '');
      let uri = `${base}/favicon`;
      if (this.ctx.fileContents.has(`${uri}/favicon.ico`)) {
        if (request.conflict == null) {
          throw new MockClientError('destinationAlreadyExists', 'The folder already exists.');
        }
        if (request.conflict === 'keepBoth') uri = `${base}/favicon%20(1)`;
      }
      this.ctx.fileContents.set(`${uri}/favicon.ico`, new Uint8Array());
      return {
        folder: { ...request.folder, uri },
        files: ['favicon.ico'],
        html: '<link rel="icon" href="/favicon.ico">',
      };
    });
  }

  createFileWithContent(
    location: Location,
    dataBase64: string,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('createFileWithContent', signal, () => {
      if (this.ctx.fileContents.has(location.uri)) {
        throw new MockClientError('destinationAlreadyExists', 'The file already exists.');
      }
      this.ctx.fileContents.set(
        location.uri,
        Uint8Array.from(atob(dataBase64), (character) => character.charCodeAt(0)),
      );
    });
  }

  saveEditableFile(
    request: SaveEditableFileRequest,
    signal?: AbortSignal,
  ): Promise<EditableFileSave> {
    return this.ctx.perform('readFileRange', signal, () => {
      const existing = this.ctx.fileContentFor(request.location.uri);
      if (!request.overwriteConflict && request.expectedRevision !== String(existing.length)) {
        throw new MockClientError('fileRevisionConflict', 'The file changed after it was loaded.');
      }
      // The mock stores UTF-8 whatever encoding was asked for.
      const bytes = new TextEncoder().encode(request.content);
      this.ctx.fileContents.set(request.destination?.uri ?? request.location.uri, bytes);
      return {
        revision: String(bytes.length),
        size: bytes.length,
        overwroteConflict: request.overwriteConflict,
      };
    });
  }

  searchInFile(request: SearchInFileRequest, signal?: AbortSignal): Promise<SearchInFileResult> {
    return this.ctx.perform('searchInFile', signal, () => {
      if (request.query.length === 0) {
        throw new MockClientError('invalidRequest', 'search query must not be empty', {
          reason: 'searchQueryInvalid',
        });
      }
      const matchesOnLine = this.ctx.buildLineMatcher(request);
      const text = new TextDecoder().decode(this.ctx.fileContentFor(request.location.uri));
      const lines = text.split('\n');
      const matches: SearchInFileMatch[] = [];
      let truncated = false;
      let fileOffset = 0;
      for (let lineIndex = 0; lineIndex < lines.length && !truncated; lineIndex += 1) {
        const line = lines[lineIndex] ?? '';
        for (const [start, end] of matchesOnLine(line)) {
          if (matches.length >= 5_000) {
            truncated = true;
            break;
          }
          matches.push({
            lineNumber: lineIndex + 1,
            offset: fileOffset + start,
            length: end - start,
          });
        }
        fileOffset += line.length + 1;
      }
      return { matches, truncated };
    });
  }

  calculateFolderSize(
    request: CalculateFolderSizeRequest,
    signal?: AbortSignal,
  ): Promise<CalculateFolderSizeResult> {
    return this.ctx.perform('calculateFolderSize', signal, () => {
      if (directories[request.location.uri] === undefined) {
        throw new MockClientError('notFound', `No mock directory at ${request.location.uri}`);
      }

      let totalBytes = 0;
      let fileCount = 0;
      const stack = [request.location.uri];
      while (stack.length > 0) {
        const uri = stack.pop() as string;
        for (const fixture of directories[uri] ?? []) {
          const entry = fixtureEntry(uri, fixture);
          if (entry.kind === 'directory') {
            stack.push(entry.location.uri);
          } else {
            totalBytes += entry.size ?? 0;
            fileCount += 1;
          }
        }
      }
      // Mock fixtures have no cloud placeholders, so everything counted is on this device.
      return { totalBytes, fileCount, onDeviceBytes: totalBytes };
    });
  }

  validateRenameBatch(
    _request: ValidateRenameBatchRequest,
    signal?: AbortSignal,
  ): Promise<ValidateRenameBatchResult> {
    return this.ctx.perform('validateRenameBatch', signal, () => ({ problems: [] }));
  }

  createShareLink(_request: CreateShareLinkRequest, signal?: AbortSignal): Promise<ShareLink> {
    return this.ctx.perform('createShareLink', signal, () => ({
      url: 'https://share.example.test/mock-link',
    }));
  }

  restorePreviousVersion(_target: PreviousVersionTarget, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('restorePreviousVersion', signal, () => undefined);
  }

  openPreviousVersion(target: PreviousVersionTarget, signal?: AbortSignal): Promise<EntrySummary> {
    return this.ctx.perform('openPreviousVersion', signal, () => ({
      id: `version-${target.versionId}`,
      name: decodeURIComponent(target.location.uri.split('/').pop() ?? ''),
      location: target.location,
      kind: 'file',
      hidden: false,
      readOnly: true,
      metadataRevision: 0,
    }));
  }

  savePreviousVersionCopy(
    target: PreviousVersionTarget,
    signal?: AbortSignal,
  ): Promise<SavedVersionCopy> {
    return this.ctx.perform('savePreviousVersionCopy', signal, () => ({
      location: target.location,
    }));
  }

  previousVersions(
    _request: PreviousVersionsRequest,
    signal?: AbortSignal,
  ): Promise<PreviousVersionsResult> {
    return this.ctx.perform('previousVersions', signal, () => ({ versions: [] }));
  }

  archiveSummary(
    request: ArchiveSummaryRequest,
    signal?: AbortSignal,
  ): Promise<ArchiveSummaryResult> {
    return this.ctx.perform('archiveSummary', signal, () => {
      const archiveRootUri = request.location.uri.startsWith('file://')
        ? `archive://${request.location.uri.slice('file://'.length)}!/`
        : request.location.uri;
      const rootEntries = directories[archiveRootUri];
      if (rootEntries === undefined) {
        throw new MockClientError('notFound', `No mock archive at ${request.location.uri}`);
      }
      let uncompressedSize = 0;
      let fileCount = 0;
      let directoryCount = 0;
      const stack = [archiveRootUri];
      while (stack.length > 0) {
        const uri = stack.pop() as string;
        for (const fixture of directories[uri] ?? []) {
          const entry = fixtureEntry(uri, fixture);
          if (entry.kind === 'directory') {
            directoryCount += 1;
            stack.push(entry.location.uri);
          } else {
            fileCount += 1;
            uncompressedSize += entry.size ?? 0;
          }
        }
      }
      const outerName = request.location.uri.toLowerCase();
      const format = outerName.endsWith('.7z')
        ? '7z'
        : outerName.endsWith('.rar')
          ? 'rar'
          : outerName.endsWith('.tar.gz') || outerName.endsWith('.tgz')
            ? 'tar.gz'
            : outerName.endsWith('.tar.bz2') ||
                outerName.endsWith('.tbz2') ||
                outerName.endsWith('.tbz')
              ? 'tar.bz2'
              : outerName.endsWith('.tar.xz') || outerName.endsWith('.txz')
                ? 'tar.xz'
                : outerName.endsWith('.gz')
                  ? 'gzip'
                  : outerName.endsWith('.tar')
                    ? 'tar'
                    : 'zip';
      return {
        format,
        fileCount,
        directoryCount,
        uncompressedSize,
        compressedSize: format === 'tar' ? null : Math.max(1, Math.floor(uncompressedSize / 2)),
      };
    });
  }

  scanDiskUsage(request: ScanDiskUsageRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('scanDiskUsage', signal, () => {
      const fixtures = directories[request.location.uri];
      if (fixtures === undefined) {
        throw new MockClientError('notFound', `No mock directory at ${request.location.uri}`);
      }
      const collapsedNames = new Set(['.git', '.hg', '.svn', 'node_modules']);
      const build = (uri: string, name: string, isRoot = false): ScanDiskUsageResult['root'] => {
        const children = (directories[uri] ?? []).map((fixture) => {
          const entry = fixtureEntry(uri, fixture);
          if (entry.kind === 'directory') return build(entry.location.uri, entry.name);
          return {
            name: entry.name,
            location: entry.location,
            kind: entry.kind,
            logicalBytes: entry.size ?? 0,
            physicalBytes: entry.size ?? 0,
            collapsed: false,
            children: [],
          };
        });
        const physicalBytes = children.reduce((sum, child) => sum + child.physicalBytes, 0);
        const collapsed = collapsedNames.has(name) && !(isRoot && request.expandRoot === true);
        return {
          name,
          location: { providerId: request.location.providerId, uri },
          kind: 'directory',
          logicalBytes: physicalBytes,
          physicalBytes,
          collapsed,
          children: collapsed ? [] : children,
        };
      };
      const name = decodeURIComponent(
        request.location.uri.replace(/\/+$/u, '').split('/').at(-1) ?? '/',
      );
      const root = build(request.location.uri, name, true);
      this.finishedDiskUsageScans.set(request.scanId, root);
      // Mirrors the backend's clean-up heuristics for the one rule the fixtures can exercise; the
      // backend's 50 MB threshold is ignored because fixture sizes are tiny.
      const cleanupCandidates: NonNullable<ScanDiskUsageResult['cleanupCandidates']> = [];
      const collectCandidates = (node: ScanDiskUsageResult['root']): void => {
        for (const child of node.children) {
          if (child.kind !== 'directory') continue;
          if (child.name === 'node_modules') {
            cleanupCandidates.push({
              location: child.location,
              kind: 'nodeModules',
              logicalBytes: child.logicalBytes,
              physicalBytes: child.physicalBytes,
            });
          } else {
            collectCandidates(child);
          }
        }
      };
      collectCandidates(root);
      cleanupCandidates.sort((left, right) => right.physicalBytes - left.physicalBytes);
      const result = {
        root,
        unreadableEntries: 0,
        unreadable: [],
        scannedEntries: 1,
      };
      const first = result.root.children.at(0);
      if (first !== undefined) {
        this.ctx.eventSequence += 1;
        this.ctx.emit({
          eventId: this.ctx.eventSequence,
          timestamp: new Date().toISOString(),
          workspaceId: request.workspaceId as WorkspaceId,
          payload: {
            type: 'diskUsage.progress',
            scanId: request.scanId,
            tree: encodeDiskUsageTree({
              ...result.root,
              logicalBytes: first.logicalBytes,
              physicalBytes: first.physicalBytes,
              children: [first],
            }),
            unreadableEntries: 0,
            unreadable: [],
            scannedEntries: 1,
            isComplete: false,
          },
        });
      }
      this.ctx.eventSequence += 1;
      this.ctx.emit({
        eventId: this.ctx.eventSequence,
        timestamp: new Date().toISOString(),
        workspaceId: request.workspaceId as WorkspaceId,
        payload: {
          type: 'diskUsage.progress',
          scanId: request.scanId,
          tree: encodeDiskUsageTree(result.root),
          unreadableEntries: 0,
          unreadable: [],
          scannedEntries: 1,
          cleanupCandidates,
          isComplete: true,
        },
      });
      return undefined;
    });
  }

  cancelDiskUsage(_scanId: string, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('cancelDiskUsage', signal, () => undefined);
  }

  saveDiskUsageScan(
    request: SaveDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<SavedDiskUsageScan> {
    return this.ctx.perform('saveDiskUsageScan', signal, () => {
      const root = this.finishedDiskUsageScans.get(request.scanId);
      if (root === undefined) throw new MockClientError('notFound', 'No finished scan to save');
      const saved: SavedDiskUsageScan = {
        id: crypto.randomUUID(),
        createdAt: new Date().toISOString(),
        location: root.location,
        logicalBytes: root.logicalBytes,
        physicalBytes: root.physicalBytes,
      };
      this.savedDiskUsageScans.unshift(saved);
      return saved;
    });
  }

  listSavedDiskUsageScans(
    request: ListSavedDiskUsageScansRequest,
    signal?: AbortSignal,
  ): Promise<ListSavedDiskUsageScansResult> {
    return this.ctx.perform('listSavedDiskUsageScans', signal, () => ({
      scans: this.savedDiskUsageScans.filter((scan) => scan.location.uri === request.location.uri),
    }));
  }

  deleteSavedDiskUsageScan(
    request: DeleteSavedDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('deleteSavedDiskUsageScan', signal, () => {
      const index = this.savedDiskUsageScans.findIndex((scan) => scan.id === request.id);
      if (index >= 0) this.savedDiskUsageScans.splice(index, 1);
    });
  }

  compareDiskUsageScan(
    request: CompareDiskUsageScanRequest,
    signal?: AbortSignal,
  ): Promise<DiskUsageComparison> {
    return this.ctx.perform('compareDiskUsageScan', signal, () => {
      const saved = this.savedDiskUsageScans.find((scan) => scan.id === request.savedId);
      if (saved === undefined) throw new MockClientError('notFound', 'No such saved scan');
      // The fixtures never change between scans, so nothing differs.
      return { saved, changes: [] };
    });
  }

  discoverApplicationUninstallCandidates(
    request: DiscoverApplicationUninstallCandidatesRequest,
    signal?: AbortSignal,
  ): Promise<DiscoverApplicationUninstallCandidatesResult> {
    return this.ctx.perform('discoverApplicationUninstallCandidates', signal, () => {
      const segments = request.location.uri.split('/');
      const rawName = segments[segments.length - 1] ?? '';
      const name = decodeURIComponent(rawName);
      if (!name.toLowerCase().endsWith('.app')) {
        throw new MockClientError(
          'notFound',
          `No mock application bundle at ${request.location.uri}`,
        );
      }
      const productName = name.slice(0, -'.app'.length);
      return {
        bundleIdentifier: `com.example.${productName.replace(/\s+/g, '')}`,
        productName,
        relatedFiles: [],
      };
    });
  }

  removeApplicationDockIcon(
    request: RemoveApplicationDockIconRequest,
    signal?: AbortSignal,
  ): Promise<RemoveApplicationDockIconResult> {
    // The mock world has no Dock to pin an icon to, so there is never anything to remove -
    // matching a real host's own normal "nothing was pinned" outcome, not an error.
    void request;
    return this.ctx.perform('removeApplicationDockIcon', signal, () => ({ removed: false }));
  }

  gitFileHistory(
    request: GitFileHistoryRequest,
    signal?: AbortSignal,
  ): Promise<GitFileHistoryResult> {
    return this.ctx.perform('gitFileHistory', signal, () => mockGitHistory(request.location));
  }

  gitRepository(request: GitRepositoryRequest, signal?: AbortSignal): Promise<GitRepositoryResult> {
    return this.ctx.perform('gitRepository', signal, () => mockGitRepository(request.location));
  }

  gitFileDiff(request: GitFileDiffRequest, signal?: AbortSignal): Promise<GitFileDiffResult> {
    return this.ctx.perform('gitFileDiff', signal, () => mockGitFileDiff(this.ctx, request));
  }

  gitStage(request: GitStageRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('gitStage', signal, () => mockGitStage(this.ctx, request));
  }

  gitDiscard(request: GitDiscardRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('gitDiscard', signal, () => mockGitDiscard(this.ctx, request));
  }

  gitStaged(request: GitStagedRequest, signal?: AbortSignal): Promise<GitStagedResult> {
    return this.ctx.perform('gitStaged', signal, () => mockGitStaged(this.ctx, request.location));
  }

  fileTags(request: FileTagsRequest, signal?: AbortSignal): Promise<FileTagsResult> {
    return this.ctx.perform('fileTags', signal, () => ({
      tags: request.locations.flatMap((location) => {
        const tagged = this.tags.get(tagKey(location));
        return tagged ? [{ location, tagIds: [...tagged.ids] }] : [];
      }),
    }));
  }

  assignFileTag(request: AssignFileTagRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('assignFileTag', signal, () => {
      if (!this.tagDefs.has(request.tagId)) {
        throw new Error('unknown tag');
      }
      for (const location of request.locations) {
        const key = tagKey(location);
        const tagged = this.tags.get(key) ?? { location, ids: new Set<string>() };
        if (request.assigned) {
          tagged.ids.add(request.tagId);
          this.tags.set(key, tagged);
        } else {
          tagged.ids.delete(request.tagId);
          if (tagged.ids.size === 0) {
            this.tags.delete(key);
          }
        }
      }
    });
  }

  listFileTags(signal?: AbortSignal): Promise<ListFileTagsResult> {
    return this.ctx.perform('listFileTags', signal, () => ({
      tags: [...this.tagDefs.values()].map((tag) => ({
        tag,
        count: [...this.tags.values()].filter((tagged) => tagged.ids.has(tag.id)).length,
      })),
    }));
  }

  private assertTagName(name: string, exceptId?: string): string {
    const trimmed = name.trim();
    if (!trimmed) {
      throw new Error('tag name is empty');
    }
    const lower = trimmed.toLowerCase();
    for (const tag of this.tagDefs.values()) {
      if (tag.id !== exceptId && tag.name.toLowerCase() === lower) {
        throw new Error('a tag with that name already exists');
      }
    }
    return trimmed;
  }

  createFileTag(request: CreateFileTagRequest, signal?: AbortSignal): Promise<FileTag> {
    return this.ctx.perform('createFileTag', signal, () => {
      const tag: FileTag = {
        id: crypto.randomUUID(),
        name: this.assertTagName(request.name),
        color: request.color,
      };
      this.tagDefs.set(tag.id, tag);
      return tag;
    });
  }

  updateFileTag(request: UpdateFileTagRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('updateFileTag', signal, () => {
      const tag = this.tagDefs.get(request.id);
      if (!tag) {
        throw new Error('unknown tag');
      }
      const name = request.name !== undefined ? this.assertTagName(request.name, tag.id) : tag.name;
      this.tagDefs.set(tag.id, { ...tag, name, color: request.color ?? tag.color });
    });
  }

  deleteFileTag(request: DeleteFileTagRequest, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('deleteFileTag', signal, () => {
      this.tagDefs.delete(request.id);
      for (const [key, tagged] of this.tags) {
        tagged.ids.delete(request.id);
        if (tagged.ids.size === 0) {
          this.tags.delete(key);
        }
      }
    });
  }

  switchGitBranch(
    request: SwitchGitBranchRequest,
    signal?: AbortSignal,
  ): Promise<SwitchGitBranchResult> {
    void request;
    return this.ctx.perform('switchGitBranch', signal, () => ({ switched: false, conflicts: [] }));
  }

  listConnections(signal?: AbortSignal): Promise<Connection[]> {
    return this.ctx.perform('listConnections', signal, () =>
      [...this.ctx.connections.values()].map((connection) => structuredClone(connection)),
    );
  }

  createConnection(request: CreateConnectionRequest, signal?: AbortSignal): Promise<Connection> {
    return this.ctx.perform('createConnection', signal, () => {
      this.ctx.connectionSequence += 1;
      const now = '2026-01-01T00:00:00.000Z';
      const connection: Connection = {
        id: `mock-connection-${this.ctx.connectionSequence}`,
        name: request.name,
        kind: request.kind,
        configuration: request.configuration,
        hasCredential: request.secret != null,
        status: 'disconnected',
        rootLocation:
          request.kind === 'oneDrive'
            ? `onedrive://mock-connection-${this.ctx.connectionSequence}/`
            : null,
        createdAt: now,
        updatedAt: now,
      };
      this.ctx.connections.set(connection.id, connection);
      return structuredClone(connection);
    });
  }

  getConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return this.ctx.perform('getConnection', signal, () =>
      structuredClone(this.ctx.requireConnection(connectionId)),
    );
  }

  updateConnection(
    connectionId: ConnectionId,
    request: UpdateConnectionRequest,
    signal?: AbortSignal,
  ): Promise<Connection> {
    return this.ctx.perform('updateConnection', signal, () => {
      const existing = this.ctx.requireConnection(connectionId);
      const updated: Connection = {
        ...existing,
        name: request.name,
        kind: request.kind,
        configuration: request.configuration,
        hasCredential: request.secret != null ? true : existing.hasCredential,
        updatedAt: '2026-01-01T00:00:00.000Z',
      };
      this.ctx.connections.set(connectionId, updated);
      return structuredClone(updated);
    });
  }

  deleteConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('deleteConnection', signal, () => {
      this.ctx.requireConnection(connectionId);
      this.ctx.connections.delete(connectionId);
    });
  }

  connectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return this.ctx.perform('connectConnection', signal, () => {
      const connection = this.ctx.requireConnection(connectionId);
      const updated: Connection = {
        ...connection,
        status: evaluateMockConnectionStatus(connection),
      };
      this.ctx.connections.set(connectionId, updated);
      return structuredClone(updated);
    });
  }

  disconnectConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return this.ctx.perform('disconnectConnection', signal, () => {
      const connection = this.ctx.requireConnection(connectionId);
      const updated: Connection = { ...connection, status: 'disconnected' };
      this.ctx.connections.set(connectionId, updated);
      return structuredClone(updated);
    });
  }

  /** Evaluates status without persisting it, mirroring the backend's `test` semantics. */
  testConnection(connectionId: ConnectionId, signal?: AbortSignal): Promise<Connection> {
    return this.ctx.perform('testConnection', signal, () => {
      const connection = this.ctx.requireConnection(connectionId);
      return structuredClone({ ...connection, status: evaluateMockConnectionStatus(connection) });
    });
  }

  beginOneDriveAuthorization(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<BeginOneDriveAuthorizationResponse> {
    return this.ctx.perform('beginOneDriveAuthorization', signal, () => {
      const connection = this.ctx.requireConnection(connectionId);
      if (connection.configuration.kind !== 'oneDrive') {
        throw new MockClientError('invalidRequest', 'Only OneDrive connections can be authorized', {
          reason: 'notOnedriveConnection',
        });
      }
      this.ctx.oneDriveAuthorizationSequence += 1;
      const attemptId = `mock-onedrive-authorization-${this.ctx.oneDriveAuthorizationSequence}`;
      this.ctx.oneDriveAuthorizations.set(attemptId, {
        connectionId,
        attempt: { id: attemptId, status: { state: 'pending' } },
      });
      return {
        attemptId,
        authorizationUrl: `https://login.microsoftonline.com/common/oauth2/v2.0/authorize?state=${attemptId}`,
      };
    });
  }

  listOneDriveDrives(
    connectionId: ConnectionId,
    signal?: AbortSignal,
  ): Promise<OneDriveDriveOptions> {
    return this.ctx.perform('listOneDriveDrives', signal, () => {
      this.ctx.requireConnection(connectionId);
      return {
        options: [
          { label: 'My files', kind: 'myFiles' },
          {
            label: 'Budget',
            kind: 'sharedWithMe',
            selection: { driveId: 'mock-drive', itemId: 'mock-item', label: 'Budget' },
          },
          {
            label: 'Team / Documents',
            kind: 'siteLibrary',
            selection: { driveId: 'mock-library', label: 'Team / Documents' },
          },
        ],
      };
    });
  }

  getOneDriveAuthorizationAttempt(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return this.ctx.perform('getOneDriveAuthorizationAttempt', signal, () => {
      const authorization = this.ctx.oneDriveAuthorizations.get(attemptId);
      if (authorization === undefined) {
        throw new MockClientError('notFound', `No mock OneDrive authorization ${attemptId}`);
      }
      if (authorization.attempt.status.state === 'pending') {
        const connection = this.ctx.requireConnection(authorization.connectionId);
        if (connection.configuration.kind !== 'oneDrive') {
          throw new MockClientError(
            'invalidRequest',
            'Connection kind changed during authorization',
            { reason: 'notOnedriveConnection' },
          );
        }
        const email = connection.configuration.accountHint ?? 'mock.user@example.test';
        const authorized: Connection = {
          ...connection,
          configuration: {
            ...connection.configuration,
            displayName: 'Mock Microsoft User',
            email,
            driveType: connection.configuration.accountHint === null ? 'personal' : 'business',
          },
          hasCredential: true,
          status: 'connected',
          rootLocation: `onedrive://${connection.id}/`,
          updatedAt: '2026-01-01T00:00:00.000Z',
        };
        this.ctx.connections.set(connection.id, authorized);
        authorization.attempt = {
          id: attemptId,
          status: { state: 'succeeded', connection: authorized },
        };
      }
      return structuredClone(authorization.attempt);
    });
  }

  cancelOneDriveAuthorization(
    attemptId: string,
    signal?: AbortSignal,
  ): Promise<OneDriveAuthorizationAttempt> {
    return this.ctx.perform('cancelOneDriveAuthorization', signal, () => {
      const authorization = this.ctx.oneDriveAuthorizations.get(attemptId);
      if (authorization === undefined) {
        throw new MockClientError('notFound', `No mock OneDrive authorization ${attemptId}`);
      }
      if (authorization.attempt.status.state === 'pending') {
        authorization.attempt = { id: attemptId, status: { state: 'cancelled' } };
      }
      return structuredClone(authorization.attempt);
    });
  }

  /**
   * Mock mode never performs a real network dial, so there is no host key to
   * present - every connection reports as already trusted, matching
   * `evaluateMockConnectionStatus` never producing `hostKeyUnverified`/
   * `hostKeyMismatch`.
   */
  probeSshHostKey(connectionId: ConnectionId, signal?: AbortSignal): Promise<HostKeyProbe> {
    return this.ctx.perform('probeSshHostKey', signal, () => {
      this.ctx.requireConnection(connectionId);
      return { status: 'trusted', fingerprint: 'SHA256:mock-fingerprint' };
    });
  }

  acceptSshHostKey(
    connectionId: ConnectionId,
    _fingerprint: string,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('acceptSshHostKey', signal, () => {
      this.ctx.requireConnection(connectionId);
    });
  }

  previewSshConfigImport(signal?: AbortSignal): Promise<SshConfigPreview> {
    return this.ctx.perform('previewSshConfigImport', signal, () => ({
      source: '~/.ssh/config',
      found: true,
      hosts: [],
    }));
  }

  importSshConfig(
    _aliases: readonly string[],
    signal?: AbortSignal,
  ): Promise<SshConfigImportResult> {
    return this.ctx.perform('importSshConfig', signal, () => ({
      created: 0,
      updated: 0,
      missing: [],
    }));
  }

  answerSshPrompt(
    _promptId: string,
    _answers: readonly string[] | null,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('answerSshPrompt', signal, () => undefined);
  }
}
