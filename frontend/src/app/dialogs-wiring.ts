import m from 'mithril';
import type { FileManagerClient } from '../api/client/file-manager-client';
import { CHANGE_ATTRIBUTES_ACTION_ID } from '../features/attributes/attribute-form';
import { AUDIO_TAGS_ACTION_ID, isAudioName } from '../features/audio-tags/tag-form';
import { RULES_ACTION_ID } from '../features/automation-rules/rule-form';
import {
  COMPRESS_COMICS_ACTION_ID,
  isComicEntry,
} from '../features/comic-compression/comic-compression';
import {
  createFaviconController,
  FAVICON_ACTION_ID,
  isFaviconSource,
} from '../features/favicon/favicon-controller';
import {
  COMPARE_BY_CONTENT_ACTION_ID,
  COMPARE_FILES_ACTION_ID,
  RESOLVE_CONFLICTS_ACTION_ID,
  resolveDiffPair,
} from '../features/file-diff/file-diff-actions';
import { CONVERT_GEO_ACTION_ID, isConvertibleGeoFile } from '../features/geo/convert-geo-actions';
import { MINIFY_GEO_ACTION_ID } from '../features/geo/minify-geo-actions';
import {
  IMAGE_BATCH_ACTION_ID,
  IMAGE_PRESET_ACTION_PREFIX,
  isTransformableImage,
} from '../features/image-batch/image-batch-form';
import { SHOW_ON_MAP_ACTION_ID } from '../features/image-map/image-map-actions';
import {
  EDIT_IMAGE_METADATA_ACTION_ID,
  isMetadataEditable,
  supportsRichFields,
} from '../features/image-metadata/image-metadata-edit';
import { LAN_TRANSFER_ACTION_ID } from '../features/lan-transfer/lan-offers';
import type { PaneDirectoryView } from '../features/navigation/navigation';
import { parentLocation } from '../features/navigation/navigation';
import {
  QUICK_CAPTURE_ACTION_ID,
  SAVE_TERMINAL_NOTE_ACTION_ID,
  SET_UP_NOTES_ACTION_ID,
  TODAYS_NOTE_ACTION_ID,
} from '../features/notes/notes-actions';
import { createPdfPasswordRetry, type PdfRun } from '../features/pdf-tools/pdf-password-retry';
import { actionsFor, PDF_TOOLS_ACTION_ID, pdfSources } from '../features/pdf-tools/pdf-tools-form';
import {
  ANNOTATE_PHOTOS_ACTION_ID,
  CLEAN_UP_SIDECARS_ACTION_ID,
  CLUSTER_PHOTOS_ACTION_ID,
  WRITE_BACK_PHOTOS_ACTION_ID,
} from '../features/photos/photo-actions';
import type { QueueMode } from '../features/player/play-selection';
import {
  collectMedia,
  MAX_QUEUED_TRACKS,
  queueItemsFromEntries,
  queueTitle,
} from '../features/player/play-selection';
import {
  COMPARE_SNAPSHOT_ACTION_ID,
  FIND_BROKEN_LINKS_ACTION_ID,
  FIND_MUSIC_DUPLICATES_ACTION_ID,
  MEDIA_QUEUE_ACTIONS,
  OPEN_LINK_AT_CURSOR_ACTION_ID,
  REVEAL_LINK_AT_CURSOR_ACTION_ID,
  SAVE_PLAYLIST_ACTION_ID,
  SAVE_SNAPSHOT_ACTION_ID,
} from '../features/player/player-actions';
import type { PlaylistExportFormat, PlaylistPathStyle } from '../features/playlist/playlist-writer';
import { writePlaylist } from '../features/playlist/playlist-writer';
import { PREVIOUS_VERSIONS_ACTION_ID } from '../features/previous-versions/previous-versions-actions';
import { RECIPES_ACTION_ID } from '../features/recipes/recipe-form';
import { isJsonlFile, JSONL_INDEX_ACTION_ID } from '../features/semantic/jsonl-index';
import {
  importSkosFile,
  isSkosCandidate,
  SKOS_IMPORT_ACTION_ID,
} from '../features/semantic/skos-import';
import {
  bundleFile,
  SETTINGS_TRANSFER_ACTION_ID,
} from '../features/settings-transfer/transfer-form';
import { SHARE_ACTION_ID, type ShareOption, shareOptions } from '../features/share/share-options';
import { defaultSnapshotName, isSnapshotFileName } from '../features/snapshots/snapshot-state';
import {
  COMBINE_FILES_ACTION_ID,
  isCombinablePart,
  isSplittable,
  SPLIT_FILE_ACTION_ID,
} from '../features/split/split-actions';
import { SYNC_PROFILES_ACTION_ID } from '../features/sync-profiles/sync-profile-actions';
import { errorText, t } from '../i18n';
import type {
  ActionInvocationContext,
  AudioTagEdit,
  ChangeAttributes,
  ComicCompression,
  EntrySummary,
  GeoTransform,
  ImageMetadataEdit,
  ImageTransform,
  Location,
  PaneId,
  PdfEdit,
  SplitFile,
  TabId,
  WorkspaceProjection,
} from '../models';
import { toast } from '../utilities/toast';
import { actedOn } from './acted-on';
/** Sets up the dialogWiring feature wiring and returns its functions. */
import { setOverlay } from './overlays';
import { ui } from './panels';
import { requests, setRequest } from './requests';
import type { ShellState } from './shell-state';

/** The narrow cross-cutting surface dialog/action wiring needs from the shell. */
export interface DialogCore {
  readonly activeTabKey: (paneId: PaneId) => string;
  readonly refetchAffectedPanes: (
    paneId?: PaneId,
    options?: {
      readonly background?: boolean;
      readonly settleMs?: number;
      readonly force?: boolean;
    },
  ) => void;
  readonly selectTab: (client: FileManagerClient, paneId: PaneId, tabId: TabId) => void;
  readonly replaceWorkspace: (next: WorkspaceProjection) => void;
  readonly activatePane: (client: FileManagerClient, paneId: PaneId) => Promise<void>;
  readonly actOnLinkAtCursor: (mode: 'open' | 'reveal') => void;
  readonly beginShowOnMap: (invocation: ActionInvocationContext | undefined) => void;
  /** Carries out a git action on files; `false` for any other action. */
  readonly runGitAction: (
    actionId: string,
    invocation: ActionInvocationContext | undefined,
  ) => boolean;
}

export function createDialogWiring(shellState: ShellState, core: DialogCore) {
  function beginSaveSnapshot(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const selectedFolders = (directory?.entries ?? []).filter(
      (entry) => ids.has(entry.id) && entry.kind === 'directory',
    );
    const folder = selectedFolders.length === 1 ? selectedFolders[0] : undefined;
    const root =
      folder?.location ??
      (directory?.location?.providerId === 'basket' ? undefined : directory?.location);
    if (root === undefined) {
      toast({ text: t('snapshots', 'selectFolder') });
      return;
    }
    const name =
      folder?.name ?? decodeURIComponent(root.uri.replace(/\/+$/u, '').split('/').pop() ?? '');
    setRequest(shellState, 'saveSnapshotRequest', {
      root,
      directory: parentLocation(root),
      defaultName: defaultSnapshotName(name),
    });
    m.redraw();
  }

  function beginSnapshotComparison(invocation: ActionInvocationContext | undefined): void {
    const currentWorkspace = ui(shellState).workspace;
    const paneId = invocation?.paneId ?? currentWorkspace?.activePaneId;
    if (
      currentWorkspace === undefined ||
      paneId === undefined ||
      shellState.snapshotController === undefined
    )
      return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const snapshot = (directory?.entries ?? []).find(
      (entry) => ids.has(entry.id) && entry.kind === 'file' && isSnapshotFileName(entry.name),
    );
    if (snapshot === undefined) {
      toast({ text: t('snapshots', 'selectSnapshot') });
      return;
    }
    const otherPaneId = currentWorkspace.paneOrder.find((candidate) => candidate !== paneId);
    const target =
      (otherPaneId === undefined
        ? undefined
        : shellState.directories.get(core.activeTabKey(otherPaneId))?.location) ??
      directory?.location;
    if (target === undefined || target.providerId === 'basket') {
      toast({ text: t('snapshots', 'noTarget') });
      return;
    }
    void shellState.snapshotController.start({
      type: 'compare',
      snapshot: snapshot.location,
      target,
    });
  }

  function beginLinkDoctorScan(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (shellState.linkDoctorController === undefined || paneId === undefined) return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const folders = (directory?.entries ?? [])
      .filter((entry) => ids.has(entry.id) && entry.kind === 'directory')
      .map((entry) => entry.location);
    const roots =
      folders.length > 0
        ? folders
        : directory?.location === undefined || directory.location.providerId === 'basket'
          ? []
          : [directory.location];
    if (roots.length === 0) {
      toast({ text: t('linkDoctor', 'noFolder') });
      return;
    }
    void shellState.linkDoctorController.start(roots);
  }

  function beginPhotoAnnotation(
    invocation: ActionInvocationContext | undefined,
    mode: 'annotate' | 'orphans' = 'annotate',
  ): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (shellState.photoAnnotationController === undefined || paneId === undefined) return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const selected = (directory?.entries ?? []).find(
      (entry) => ids.has(entry.id) && entry.kind === 'directory',
    );
    const root =
      selected?.location ??
      (directory?.location === undefined || directory.location.providerId === 'basket'
        ? undefined
        : directory.location);
    if (root === undefined) {
      toast({ text: t('photoAnnotation', 'noFolder') });
      return;
    }
    void (mode === 'orphans'
      ? shellState.photoAnnotationController.openOrphans(root)
      : shellState.photoAnnotationController.open(root));
  }

  /** Opens the write-back dialog for the selected files only; never a folder (task 0428). */
  function beginPhotoWriteBack(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (shellState.photoWriteBackController === undefined || paneId === undefined) return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const photos = (directory?.entries ?? [])
      .filter((entry) => ids.has(entry.id) && entry.kind === 'file')
      .map((entry) => entry.location);
    if (photos.length === 0) {
      toast({ text: t('photoWriteBack', 'noSelection') });
      return;
    }
    void shellState.photoWriteBackController.open(photos);
  }

  function beginMusicDuplicateScan(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (shellState.musicDuplicatesController === undefined || paneId === undefined) return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const folders = (directory?.entries ?? [])
      .filter((entry) => ids.has(entry.id) && entry.kind === 'directory')
      .map((entry) => entry.location);
    const roots =
      folders.length > 0
        ? folders
        : directory?.location === undefined || directory.location.providerId === 'basket'
          ? []
          : [directory.location];
    if (roots.length === 0) {
      toast({ text: t('musicDuplicates', 'noFolder') });
      return;
    }
    void shellState.musicDuplicatesController.start(roots);
  }

  function beginSavePlaylist(invocation: ActionInvocationContext | undefined): void {
    const currentWorkspace = ui(shellState).workspace;
    const paneId = invocation?.paneId ?? currentWorkspace?.activePaneId;
    if (currentWorkspace === undefined || paneId === undefined) return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const selection = shellState.selections.get(core.activeTabKey(paneId));
    const ids = new Set(invocation?.selectedEntryIds ?? selection?.selectedEntryIds ?? []);
    const inBasket = directory?.location?.providerId === 'basket';
    const chosen = (directory?.entries ?? []).filter((entry) =>
      ids.size > 0 ? ids.has(entry.id) : inBasket,
    );
    const writable = (
      view: PaneDirectoryView | undefined,
    ): view is PaneDirectoryView & {
      readonly location: Location;
    } =>
      view?.location !== undefined &&
      view.location.providerId !== 'basket' &&
      view.writable !== false;
    const otherPaneId = currentWorkspace.paneOrder.find((candidate) => candidate !== paneId);
    const target = writable(directory)
      ? directory
      : otherPaneId === undefined
        ? undefined
        : shellState.directories.get(core.activeTabKey(otherPaneId));
    if (!writable(target)) {
      toast({ text: t('playlistExport', 'noDestination') });
      return;
    }
    const pane = currentWorkspace.panesById[paneId];
    const tab = pane?.tabsById[pane.activeTabId];
    void collectMedia(chosen, {
      client: shellState.client,
      workspaceId: currentWorkspace.id,
      view: {
        ...(tab?.view.sort === undefined ? {} : { sort: tab.view.sort }),
        ...(tab === undefined
          ? {}
          : { showHidden: tab.view.showHidden, foldersFirst: tab.view.foldersFirst }),
      },
      recursive: false,
    })
      .then(({ entries }) => {
        if (entries.length === 0) {
          toast({ text: t('playlistExport', 'nothingToSave') });
          return;
        }
        setRequest(shellState, 'savePlaylistRequest', {
          tracks: entries.map((entry) => ({
            location: entry.location,
            title: queueTitle(entry),
            durationSeconds: undefined,
          })),
          directory: target.location,
        });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({ text: errorText(error) });
      });
  }

  function beginMinifyGeo(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const files = (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter(
      (entry) => ids.has(entry.id) && isConvertibleGeoFile(entry),
    );
    if (files.length === 0) {
      toast({ text: t('geoConvert', 'noFiles') });
      return;
    }
    setRequest(shellState, 'minifyGeoRequest', {
      files: files.map((entry) => ({ location: entry.location, name: entry.name })),
    });
    m.redraw();
  }

  function confirmMinifyGeo(transform: GeoTransform): void {
    const request = requests(shellState).minifyGeoRequest;
    setRequest(shellState, 'minifyGeoRequest', undefined);
    if (request === undefined) return;
    void shellState.opsController
      .transformGeo(
        request.files.map((file) => file.location),
        transform,
      )
      .then(() => {
        toast({ text: t('geoMinify', 'started', request.files.length) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('geoMinify', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function selectionWithOtherFolder(
    invocation: ActionInvocationContext | undefined,
  ):
    | { readonly selected: readonly EntrySummary[]; readonly otherPaneFolder?: Location }
    | undefined {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return undefined;
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const selected = (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter(
      (entry) => ids.has(entry.id),
    );
    const otherPaneId = ui(shellState).workspace?.paneOrder.find(
      (candidate) => candidate !== paneId,
    );
    const other =
      otherPaneId === undefined
        ? undefined
        : shellState.directories.get(core.activeTabKey(otherPaneId))?.location;
    return other === undefined || other.providerId === 'basket'
      ? { selected }
      : { selected, otherPaneFolder: other };
  }

  function selectedEntriesOf(
    paneId: PaneId,
    explicitIds?: readonly string[],
  ): readonly EntrySummary[] {
    const ids = new Set(
      explicitIds ?? shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ?? [],
    );
    return (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter((entry) =>
      ids.has(entry.id),
    );
  }

  function beginCompareFiles(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const otherPaneId = ui(shellState).workspace?.paneOrder.find(
      (candidate) => candidate !== paneId,
    );
    const pair = resolveDiffPair(
      selectedEntriesOf(paneId, invocation?.selectedEntryIds),
      otherPaneId === undefined ? [] : selectedEntriesOf(otherPaneId),
      ui(shellState).workspace?.paneOrder[0] === paneId,
    );
    if (pair === undefined) {
      toast({ text: t('fileDiff', 'selectTwoFiles') });
      return;
    }
    setRequest(shellState, 'fileDiffRequest', {
      left: { location: pair.left.location, name: pair.left.name },
      right: { location: pair.right.location, name: pair.right.name },
      ...(pair.base === undefined
        ? {}
        : { base: { location: pair.base.location, name: pair.base.name } }),
    });
    m.redraw();
  }

  function beginResolveConflicts(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const [entry, more] = selectedEntriesOf(paneId, invocation?.selectedEntryIds);
    if (entry === undefined || more !== undefined || entry.kind !== 'file') {
      toast({ text: t('fileDiff', 'selectOneFile') });
      return;
    }
    setRequest(shellState, 'fileDiffRequest', {
      conflicted: { location: entry.location, name: entry.name },
    });
    m.redraw();
  }

  function beginPreviousVersions(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const [entry] = selectedEntriesOf(paneId, invocation?.selectedEntryIds);
    const folder = shellState.directories.get(core.activeTabKey(paneId))?.location;
    const target =
      entry ?? (folder === undefined ? undefined : { location: folder, name: folder.uri });
    if (target === undefined) {
      toast({ text: t('previousVersions', 'selectOne') });
      return;
    }
    setRequest(shellState, 'previousVersionsRequest', {
      location: target.location,
      name:
        entry?.name ?? decodeURIComponent(target.name.replace(/\/+$/u, '').split('/').pop() ?? ''),
    });
    m.redraw();
  }

  function beginIndexJsonl(invocation: ActionInvocationContext | undefined): void {
    const context = selectionWithOtherFolder(invocation);
    const file = (context?.selected ?? []).find(isJsonlFile);
    const workspaceId = ui(shellState).workspace?.id;
    if (file === undefined || workspaceId === undefined) {
      toast({ text: t('availability', 'selectFiles') });
      return;
    }
    setRequest(shellState, 'jsonlIndexRequest', {
      workspaceId,
      location: file.location,
      name: file.name,
    });
    m.redraw();
  }

  function beginImportSkos(invocation: ActionInvocationContext | undefined): void {
    const file = (selectionWithOtherFolder(invocation)?.selected ?? []).find(isSkosCandidate);
    if (file === undefined) {
      toast({ text: t('availability', 'selectFiles') });
      return;
    }
    importSkosFile(shellState.client, file).then(
      (vocabulary) => {
        toast({
          text:
            vocabulary === undefined
              ? t('semanticVocabulary', 'severalSchemes')
              : t('semanticVocabulary', 'importedFromFile', { name: vocabulary.name }),
        });
        m.redraw();
      },
      (cause: unknown) => {
        toast({
          text: t('semanticVocabulary', 'importFileFailed', {
            message: cause instanceof Error ? cause.message : String(cause),
          }),
        });
        m.redraw();
      },
    );
  }

  function beginSplitFile(invocation: ActionInvocationContext | undefined): void {
    const context = selectionWithOtherFolder(invocation);
    const files = (context?.selected ?? []).filter(isSplittable);
    if (context === undefined || files.length === 0) {
      toast({ text: t('splitCombine', 'noSelection') });
      return;
    }
    setRequest(shellState, 'splitFileRequest', {
      files: files.map((entry) => ({
        location: entry.location,
        name: entry.name,
        size: entry.size ?? 0,
      })),
      ...(context.otherPaneFolder === undefined
        ? {}
        : { otherPaneFolder: context.otherPaneFolder }),
    });
    m.redraw();
  }

  function confirmSplitFile(
    split: SplitFile,
    destination: Location | undefined,
    count: number,
  ): void {
    const request = requests(shellState).splitFileRequest;
    setRequest(shellState, 'splitFileRequest', undefined);
    if (request === undefined) return;
    void shellState.opsController
      .splitFile(
        request.files.map((file) => file.location),
        split,
        destination,
      )
      .then(() => {
        toast({ text: t('splitCombine', 'splitStarted', count) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('splitCombine', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function beginCombineFiles(invocation: ActionInvocationContext | undefined): void {
    const context = selectionWithOtherFolder(invocation);
    const parts = (context?.selected ?? []).filter(isCombinablePart);
    if (context === undefined || parts.length === 0) {
      toast({ text: t('splitCombine', 'noParts') });
      return;
    }
    setRequest(shellState, 'combineFilesRequest', {
      parts: parts.map((entry) => entry.location),
      ...(context.otherPaneFolder === undefined
        ? {}
        : { otherPaneFolder: context.otherPaneFolder }),
    });
    m.redraw();
  }

  function confirmCombineFiles(destination: Location | undefined, name: string | undefined): void {
    const request = requests(shellState).combineFilesRequest;
    setRequest(shellState, 'combineFilesRequest', undefined);
    if (request === undefined) return;
    void shellState.opsController
      .combineFiles(request.parts, destination, name)
      .then(() => {
        toast({ text: t('splitCombine', 'combineStarted') });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('splitCombine', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function selectedEntries(invocation: ActionInvocationContext | undefined) {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return [];
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    return (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter((entry) =>
      ids.has(entry.id),
    );
  }

  function actedOnEntries(invocation: ActionInvocationContext | undefined) {
    const chosen = selectedEntries(invocation);
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return chosen;
    const key = core.activeTabKey(paneId);
    return actedOn(
      chosen,
      shellState.directories.get(key)?.entries ?? [],
      invocation?.cursorEntryId ?? shellState.selections.get(key)?.cursorEntryId,
    );
  }

  function hostHandlesHeic(): boolean {
    return ui(shellState).runtimeCapabilities?.heicImages === true;
  }

  /** The folder shown in the pane opposite the one the action came from. */
  function otherPaneFolder(invocation: ActionInvocationContext | undefined): Location | undefined {
    const workspace = ui(shellState).workspace;
    const paneId = invocation?.paneId ?? workspace?.activePaneId;
    const other = workspace?.paneOrder.find((candidate) => candidate !== paneId);
    return other === undefined
      ? undefined
      : shellState.directories.get(core.activeTabKey(other))?.location;
  }

  function selectedImages(invocation: ActionInvocationContext | undefined) {
    return selectedEntries(invocation)
      .filter((entry) => isTransformableImage(entry, hostHandlesHeic()))
      .map((entry) => ({ location: entry.location, name: entry.name }));
  }

  function beginImageBatch(invocation: ActionInvocationContext | undefined): void {
    const files = selectedImages(invocation);
    if (files.length === 0) {
      toast({ text: t('imageBatch', 'noFiles') });
      return;
    }
    const otherFolder = otherPaneFolder(invocation);
    setRequest(shellState, 'imageBatchRequest', {
      files,
      heic: hostHandlesHeic(),
      ...(otherFolder === undefined ? {} : { otherFolder }),
    });
    m.redraw();
  }

  function beginFavicon(invocation: ActionInvocationContext | undefined): void {
    const [entry] = actedOnEntries(invocation).filter((candidate) =>
      isFaviconSource(candidate.name),
    );
    if (entry === undefined) {
      toast({ text: t('favicon', 'noSource') });
      return;
    }
    const controller = createFaviconController(
      shellState.client,
      { source: entry.location, name: entry.name, folder: parentLocation(entry.location) },
      () => m.redraw(),
      () => {
        for (const paneId of ui(shellState).workspace?.paneOrder ?? [])
          core.refetchAffectedPanes(paneId);
      },
    );
    setRequest(shellState, 'faviconController', controller);
    m.redraw();
  }

  function runImageTransform(
    files: readonly Location[],
    transform: ImageTransform,
    destination?: Location,
  ): void {
    void shellState.opsController
      .transformImages(files, transform, destination)
      .then(() => {
        toast({ text: t('imageBatch', 'started', files.length) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({ text: t('imageBatch', 'failed', { message: errorText(error) }) });
      });
  }

  function confirmImageBatch(transform: ImageTransform, destination?: Location): void {
    const request = requests(shellState).imageBatchRequest;
    setRequest(shellState, 'imageBatchRequest', undefined);
    if (request === undefined) return;
    runImageTransform(
      request.files.map((file) => file.location),
      transform,
      destination,
    );
    m.redraw();
  }

  /** Runs a saved preset on the selection without a dialog (command palette). */
  function runImagePreset(name: string, invocation: ActionInvocationContext | undefined): void {
    const preset = ui(shellState).currentSettings?.imagePresets?.find(
      (candidate) => candidate.name === name,
    );
    if (preset === undefined) return;
    const files = selectedImages(invocation);
    if (files.length === 0) {
      toast({ text: t('imageBatch', 'noFiles') });
      return;
    }
    runImageTransform(
      files.map((file) => file.location),
      preset.transform,
    );
  }

  function beginRecipes(invocation: ActionInvocationContext | undefined): void {
    const workspace = ui(shellState).workspace;
    const paneId = invocation?.paneId ?? workspace?.activePaneId;
    const locationOf = (id: PaneId | undefined): Location | undefined =>
      id === undefined ? undefined : shellState.directories.get(core.activeTabKey(id))?.location;
    const active = locationOf(paneId);
    const opposite = locationOf(workspace?.paneOrder.find((id) => id !== paneId));
    const entries = actedOnEntries(invocation);
    setRequest(shellState, 'recipesRequest', {
      selection: entries.map((entry) => entry.location),
      ...(active === undefined ? {} : { active }),
      ...(opposite === undefined ? {} : { opposite }),
    });
    m.redraw();
  }

  function beginRules(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    const folder =
      paneId === undefined
        ? undefined
        : shellState.directories.get(core.activeTabKey(paneId))?.location;
    if (folder === undefined) return;
    setRequest(shellState, 'rulesRequest', { folder });
    m.redraw();
  }

  function beginLanTransfer(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    const folder =
      paneId === undefined
        ? undefined
        : shellState.directories.get(core.activeTabKey(paneId))?.location;
    if (folder === undefined) return;
    const sources = actedOnEntries(invocation).map((entry) => entry.location);
    setRequest(shellState, 'lanTransferRequest', { folder, sources });
    m.redraw();
  }

  /** Offers the ways of sharing that apply to what is acted on (task 0539). */
  function beginShare(invocation: ActionInvocationContext | undefined): void {
    const entries = actedOnEntries(invocation);
    const sources = entries.map((entry) => entry.location);
    const options = shareOptions(ui(shellState).runtimeKind, ui(shellState).platform, sources);
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    const folder =
      paneId === undefined
        ? undefined
        : shellState.directories.get(core.activeTabKey(paneId))?.location;
    const choose = (option: ShareOption): void => {
      setRequest(shellState, 'shareMenuRequest', undefined);
      const [only] = entries;
      if (option === 'qr' || option === 'serverLink') {
        setRequest(shellState, 'lanShareRequest', {
          kind: option === 'qr' ? 'lan' : 'server',
          // Elsewhere the page only lists what is running.
          sources: sources.every((source) => source.providerId === 'local') ? sources : [],
          folder: folder?.providerId === 'local' ? folder : undefined,
        });
      } else if (option === 'providerLink' && only !== undefined) {
        setRequest(shellState, 'shareLinkRequest', { location: only.location, name: only.name });
      } else if (option === 'system') {
        void shellState.client.shareWithSystem(sources).catch((error: unknown) => {
          toast({ text: errorText(error) });
        });
      }
      m.redraw();
    };
    setRequest(shellState, 'shareMenuRequest', { options, choose });
    m.redraw();
  }

  function beginSettingsTransfer(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    const folder =
      paneId === undefined
        ? undefined
        : shellState.directories.get(core.activeTabKey(paneId))?.location;
    if (folder === undefined) return;
    const file = bundleFile(selectedEntries(invocation));
    setRequest(shellState, 'settingsTransferRequest', {
      folder,
      ...(file === undefined ? {} : { file }),
    });
    m.redraw();
  }

  function beginAudioTags(invocation: ActionInvocationContext | undefined): void {
    const locations = selectedEntries(invocation)
      .filter((entry) => entry.kind === 'file' && isAudioName(entry.name))
      .map((entry) => entry.location);
    if (locations.length === 0) {
      toast({ text: t('audioTags', 'noFiles') });
      return;
    }
    setRequest(shellState, 'audioTagsRequest', { locations });
    m.redraw();
  }

  function confirmAudioTags(sources: readonly Location[], edit: AudioTagEdit): void {
    setRequest(shellState, 'audioTagsRequest', undefined);
    void shellState.opsController
      .editAudioTags(sources, edit)
      .then(() => {
        toast({ text: t('audioTags', 'started') });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({ text: t('audioTags', 'failed', { message: errorText(error) }) });
      });
    m.redraw();
  }

  function beginPdfTools(invocation: ActionInvocationContext | undefined): void {
    const sources = pdfSources(selectedEntries(invocation));
    const actions = actionsFor(sources);
    if (actions.length === 0) {
      toast({ text: t('pdfTools', 'noFiles') });
      return;
    }
    setRequest(shellState, 'pdfToolsRequest', {
      files: sources.entries.map((entry) => ({ location: entry.location, name: entry.name })),
      actions,
    });
    m.redraw();
  }

  const pdfPasswordRetry = createPdfPasswordRetry((request) => {
    setRequest(shellState, 'pdfToolsRequest', request);
    m.redraw();
  });

  function confirmPdfTools(run: PdfRun, edit: PdfEdit): void {
    setRequest(shellState, 'pdfToolsRequest', undefined);
    void shellState.opsController
      .editPdf(
        run.files.map((file) => file.location),
        edit,
      )
      .then((operation) => {
        pdfPasswordRetry.started(operation.id, run);
        toast({ text: t('pdfTools', 'started') });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({ text: t('pdfTools', 'failed', { message: errorText(error) }) });
      });
    m.redraw();
  }

  function beginConvertGeo(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const files = (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter(
      (entry) => ids.has(entry.id) && isConvertibleGeoFile(entry),
    );
    if (files.length === 0) {
      toast({ text: t('geoConvert', 'noFiles') });
      return;
    }
    setRequest(shellState, 'convertGeoRequest', {
      files: files.map((entry) => ({ location: entry.location, name: entry.name })),
    });
    m.redraw();
  }

  function confirmConvertGeo(transform: GeoTransform): void {
    const request = requests(shellState).convertGeoRequest;
    setRequest(shellState, 'convertGeoRequest', undefined);
    if (request === undefined) return;
    void shellState.opsController
      .transformGeo(
        request.files.map((file) => file.location),
        transform,
      )
      .then(() => {
        toast({ text: t('geoConvert', 'started', request.files.length) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('geoConvert', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function beginChangeAttributes(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const selected = (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter(
      (entry) => ids.has(entry.id),
    );
    openChangeAttributes(selected);
  }

  function openChangeAttributes(entries: readonly EntrySummary[]): void {
    if (entries.length === 0) {
      toast({ text: t('attributes', 'noSelection') });
      return;
    }
    setRequest(shellState, 'changeAttributesRequest', {
      files: entries.map((entry) => entry.location),
    });
    m.redraw();
  }

  function confirmChangeAttributes(change: ChangeAttributes, count: number): void {
    const request = requests(shellState).changeAttributesRequest;
    setRequest(shellState, 'changeAttributesRequest', undefined);
    if (request === undefined) return;
    void shellState.opsController
      .changeAttributes(request.files, change)
      .then(() => {
        toast({ text: t('attributes', 'started', count) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('attributes', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function beginCompressComics(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const items = (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter(
      (entry) => ids.has(entry.id) && isComicEntry(entry),
    );
    if (items.length === 0) {
      toast({ text: t('comicCompression', 'noComics') });
      return;
    }
    setRequest(shellState, 'compressComicsRequest', {
      sources: items.map((entry) => entry.location),
    });
    m.redraw();
  }

  function confirmCompressComics(options: ComicCompression): void {
    const request = requests(shellState).compressComicsRequest;
    setRequest(shellState, 'compressComicsRequest', undefined);
    if (request === undefined) return;
    void shellState.opsController
      .compressComics(request.sources, options)
      .then(() => {
        toast({ text: t('comicCompression', 'started', request.sources.length) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('comicCompression', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function beginEditImageMetadata(invocation: ActionInvocationContext | undefined): void {
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return;
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const images = (shellState.directories.get(core.activeTabKey(paneId))?.entries ?? []).filter(
      (entry) => ids.has(entry.id) && isMetadataEditable(entry),
    );
    if (images.length === 0) {
      toast({ text: t('imageEdit', 'noEditableImages') });
      return;
    }
    setRequest(shellState, 'editImageMetadataRequest', {
      files: images.map((entry) => entry.location),
      richFields: supportsRichFields(images),
    });
    m.redraw();
  }

  function confirmEditImageMetadata(edit: ImageMetadataEdit): void {
    const request = requests(shellState).editImageMetadataRequest;
    setRequest(shellState, 'editImageMetadataRequest', undefined);
    if (request === undefined) return;
    void shellState.opsController
      .editImageMetadata(request.files, edit)
      .then(() => {
        toast({ text: t('imageEdit', 'started', request.files.length) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('imageEdit', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function confirmSavePlaylist(
    fileName: string,
    format: PlaylistExportFormat,
    pathStyle: PlaylistPathStyle,
  ): void {
    const request = requests(shellState).savePlaylistRequest;
    setRequest(shellState, 'savePlaylistRequest', undefined);
    if (request === undefined) return;
    const written = writePlaylist(format, request.tracks, request.directory, pathStyle);
    void shellState.opsController
      .createTextFile(request.directory, fileName, written.content)
      .then(() => {
        toast({ text: t('playlistExport', 'saved', { name: fileName }) });
        if (written.fellBackToAbsolute) toast({ text: t('playlistExport', 'fellBackToAbsolute') });
        for (const paneId of ui(shellState).workspace?.paneOrder ?? [])
          core.refetchAffectedPanes(paneId);
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('playlistExport', 'failed', {
            message: errorText(error),
          }),
        });
      });
    m.redraw();
  }

  function queueSelection(
    mode: QueueMode,
    recursive: boolean,
    invocation: ActionInvocationContext | undefined,
  ): void {
    const player = shellState.playerController;
    const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
    if (player === undefined || ui(shellState).workspace === undefined || paneId === undefined)
      return;
    const directory = shellState.directories.get(core.activeTabKey(paneId));
    const ids = new Set(
      invocation?.selectedEntryIds ??
        shellState.selections.get(core.activeTabKey(paneId))?.selectedEntryIds ??
        [],
    );
    const cursorId =
      invocation?.cursorEntryId ??
      shellState.selections.get(core.activeTabKey(paneId))?.cursorEntryId;
    const chosen = (directory?.entries ?? []).filter((entry) =>
      ids.size > 0 ? ids.has(entry.id) : entry.id === cursorId,
    );
    const workspace = ui(shellState).workspace;
    if (workspace === undefined) return;
    const pane = workspace.panesById[paneId];
    const tab = pane?.tabsById[pane.activeTabId];
    void collectMedia(chosen, {
      client: shellState.client,
      workspaceId: workspace.id,
      view: {
        ...(tab?.view.sort === undefined ? {} : { sort: tab.view.sort }),
        ...(tab === undefined
          ? {}
          : { showHidden: tab.view.showHidden, foldersFirst: tab.view.foldersFirst }),
      },
      recursive,
    })
      .then(({ entries, truncated }) => {
        if (entries.length === 0) {
          toast({ text: t('player', 'noPlayableTracks') });
          return;
        }
        const items = queueItemsFromEntries(entries);
        if (mode === 'play') player.playItems(items);
        else if (mode === 'next') player.enqueueNext(items);
        else player.enqueue(items);
        if (mode !== 'play') toast({ text: t('player', 'queued', items.length) });
        if (truncated) toast({ text: t('player', 'truncatedQueue', { n: MAX_QUEUED_TRACKS }) });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({ text: errorText(error) });
      });
  }

  function invokeClientAction(actionId: string, invocation?: ActionInvocationContext): boolean {
    if (actionId === CLUSTER_PHOTOS_ACTION_ID) {
      const paneId = invocation?.paneId ?? ui(shellState).workspace?.activePaneId;
      if (paneId === undefined) return false;
      const directory = shellState.directories.get(core.activeTabKey(paneId));
      if (directory?.location === undefined) return false;
      // Load every page of the listing so the map covers the whole folder.
      void shellState.navigation
        .loadAllPages(paneId)
        .then(() => {
          const complete = shellState.directories.get(core.activeTabKey(paneId));
          if (complete?.location !== undefined) {
            shellState.photoClusterController?.start(complete.location, complete.entries);
          }
        })
        .catch(() => undefined);
      return true;
    }
    const player = shellState.playerController;
    if (player === undefined) return false;
    if (actionId === SAVE_PLAYLIST_ACTION_ID) {
      beginSavePlaylist(invocation);
      return true;
    }
    if (actionId === MINIFY_GEO_ACTION_ID) {
      beginMinifyGeo(invocation);
      return true;
    }
    if (actionId === RULES_ACTION_ID) {
      beginRules(invocation);
      return true;
    }
    if (actionId === RECIPES_ACTION_ID) {
      beginRecipes(invocation);
      return true;
    }
    if (actionId === LAN_TRANSFER_ACTION_ID) {
      beginLanTransfer(invocation);
      return true;
    }
    if (actionId === SHARE_ACTION_ID) {
      beginShare(invocation);
      return true;
    }
    if (actionId === SETTINGS_TRANSFER_ACTION_ID) {
      beginSettingsTransfer(invocation);
      return true;
    }
    if (actionId === AUDIO_TAGS_ACTION_ID) {
      beginAudioTags(invocation);
      return true;
    }
    if (actionId === PDF_TOOLS_ACTION_ID) {
      beginPdfTools(invocation);
      return true;
    }
    if (actionId === FAVICON_ACTION_ID) {
      beginFavicon(invocation);
      return true;
    }
    if (actionId === IMAGE_BATCH_ACTION_ID) {
      beginImageBatch(invocation);
      return true;
    }
    if (actionId.startsWith(IMAGE_PRESET_ACTION_PREFIX)) {
      runImagePreset(actionId.slice(IMAGE_PRESET_ACTION_PREFIX.length), invocation);
      return true;
    }
    if (actionId === CONVERT_GEO_ACTION_ID) {
      beginConvertGeo(invocation);
      return true;
    }
    if (actionId === PREVIOUS_VERSIONS_ACTION_ID) {
      beginPreviousVersions(invocation);
      return true;
    }
    if (core.runGitAction(actionId, invocation)) return true;
    if (actionId === COMPARE_FILES_ACTION_ID) {
      beginCompareFiles(invocation);
      return true;
    }
    if (actionId === RESOLVE_CONFLICTS_ACTION_ID) {
      beginResolveConflicts(invocation);
      return true;
    }
    if (actionId === SYNC_PROFILES_ACTION_ID) {
      setOverlay(shellState, 'syncProfiles', true);
      return true;
    }
    if (actionId === COMPARE_BY_CONTENT_ACTION_ID) {
      shellState.comparisonController.startComparison('content');
      return true;
    }
    if (actionId === SPLIT_FILE_ACTION_ID) {
      beginSplitFile(invocation);
      return true;
    }
    if (actionId === JSONL_INDEX_ACTION_ID) {
      beginIndexJsonl(invocation);
      return true;
    }
    if (actionId === SKOS_IMPORT_ACTION_ID) {
      beginImportSkos(invocation);
      return true;
    }
    if (actionId === COMBINE_FILES_ACTION_ID) {
      beginCombineFiles(invocation);
      return true;
    }
    if (actionId === SHOW_ON_MAP_ACTION_ID) {
      core.beginShowOnMap(invocation);
      return true;
    }
    if (actionId === EDIT_IMAGE_METADATA_ACTION_ID) {
      beginEditImageMetadata(invocation);
      return true;
    }
    if (actionId === COMPRESS_COMICS_ACTION_ID) {
      beginCompressComics(invocation);
      return true;
    }
    if (actionId === CHANGE_ATTRIBUTES_ACTION_ID) {
      beginChangeAttributes(invocation);
      return true;
    }
    if (actionId === FIND_MUSIC_DUPLICATES_ACTION_ID) {
      beginMusicDuplicateScan(invocation);
      return true;
    }
    if (actionId === TODAYS_NOTE_ACTION_ID) {
      void shellState.notesController?.openToday();
      return true;
    }
    if (actionId === QUICK_CAPTURE_ACTION_ID) {
      void shellState.notesController?.quickCapture();
      return true;
    }
    if (actionId === SET_UP_NOTES_ACTION_ID) {
      void shellState.notesController?.openSetup();
      return true;
    }
    if (actionId === SAVE_TERMINAL_NOTE_ACTION_ID) {
      // Without an open terminal tab there is no session to save.
      if (shellState.saveTerminalNote?.() !== true) toast({ text: t('notes', 'nothingToSave') });
      return true;
    }
    if (
      actionId === OPEN_LINK_AT_CURSOR_ACTION_ID ||
      actionId === REVEAL_LINK_AT_CURSOR_ACTION_ID
    ) {
      core.actOnLinkAtCursor(actionId === OPEN_LINK_AT_CURSOR_ACTION_ID ? 'open' : 'reveal');
      return true;
    }
    if (actionId === SAVE_SNAPSHOT_ACTION_ID) {
      beginSaveSnapshot(invocation);
      return true;
    }
    if (actionId === COMPARE_SNAPSHOT_ACTION_ID) {
      beginSnapshotComparison(invocation);
      return true;
    }
    if (actionId === ANNOTATE_PHOTOS_ACTION_ID) {
      beginPhotoAnnotation(invocation);
      return true;
    }
    if (actionId === WRITE_BACK_PHOTOS_ACTION_ID) {
      beginPhotoWriteBack(invocation);
      return true;
    }
    if (actionId === CLEAN_UP_SIDECARS_ACTION_ID) {
      beginPhotoAnnotation(invocation, 'orphans');
      return true;
    }
    if (actionId === FIND_BROKEN_LINKS_ACTION_ID) {
      beginLinkDoctorScan(invocation);
      return true;
    }
    const queueAction = MEDIA_QUEUE_ACTIONS.find((candidate) => candidate.id === actionId);
    if (queueAction !== undefined) {
      queueSelection(queueAction.mode, queueAction.recursive, invocation);
      return true;
    }
    if (actionId === 'client.playerTogglePlay') player.togglePlay();
    else if (actionId === 'client.playerNext') player.next();
    else if (actionId === 'client.playerPrevious') player.previous();
    else return false;
    m.redraw();
    return true;
  }

  return {
    beginSaveSnapshot,
    beginSnapshotComparison,
    beginLinkDoctorScan,
    beginPhotoAnnotation,
    beginMusicDuplicateScan,
    beginSavePlaylist,
    beginMinifyGeo,
    confirmMinifyGeo,
    selectionWithOtherFolder,
    selectedEntriesOf,
    beginCompareFiles,
    beginSplitFile,
    confirmSplitFile,
    beginCombineFiles,
    confirmCombineFiles,
    beginConvertGeo,
    confirmConvertGeo,
    confirmImageBatch,
    confirmPdfTools,
    pdfOperationSettled: pdfPasswordRetry.settled,
    confirmAudioTags,
    beginChangeAttributes,
    openChangeAttributes,
    confirmChangeAttributes,
    beginEditImageMetadata,
    confirmEditImageMetadata,
    beginCompressComics,
    confirmCompressComics,
    confirmSavePlaylist,
    queueSelection,
    invokeClientAction,
  };
}
