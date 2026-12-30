import { t } from '../../i18n';
import type { ActionDescriptor, EntrySummary, PluginDescriptor } from '../../models';
import { COMPRESS_COMICS_ACTION_ID, isComicEntry } from '../comic-compression/comic-compression';
import {
  COMPARE_FILES_ACTION_ID,
  RESOLVE_CONFLICTS_ACTION_ID,
} from '../file-diff/file-diff-actions';
import { CONVERT_GEO_ACTION_ID, isConvertibleGeoFile } from '../geo/convert-geo-actions';
import { MINIFY_GEO_ACTION_ID } from '../geo/minify-geo-actions';
import { GIT_ACTION_IDS, GIT_COMMIT_ACTION_ID, GIT_SELECTION_ACTION_IDS } from '../git/git-actions';
import { isGeoCandidate } from '../image-map/gps-scan';
import { SHOW_ON_MAP_ACTION_ID } from '../image-map/image-map-actions';
import {
  EDIT_IMAGE_METADATA_ACTION_ID,
  isMetadataEditable,
} from '../image-metadata/image-metadata-edit';
import { archiveRootForEntry } from '../navigation/archive-location';
import { isParentEntry } from '../panes/parent-entry';
import { hasPlayableSelection } from '../player/play-selection';
import {
  MEDIA_QUEUE_ACTION_IDS,
  MEDIA_QUEUE_ACTIONS,
  SAVE_PLAYLIST_ACTION_ID,
} from '../player/player-actions';
import { isJsonlFile, JSONL_INDEX_ACTION_ID } from '../semantic/jsonl-index';
import { isSkosCandidate, SKOS_IMPORT_ACTION_ID } from '../semantic/skos-import';
import {
  COMBINE_FILES_ACTION_ID,
  isCombinablePart,
  isSplittable,
  SPLIT_FILE_ACTION_ID,
} from '../split/split-actions';

function isGitProvider(providerId: string): boolean {
  // `file` is the demo tree of the mock runtime.
  return providerId === 'local' || providerId === 'file';
}

/** A git action needs a local working tree and, apart from committing, fitting entries. */
function gitActionApplies(actionId: string, context: CommandAvailabilityContext): boolean {
  if (context.inGitRepository !== true) return false;
  if (actionId === GIT_COMMIT_ACTION_ID) return true;
  const entries = context.selectedEntries;
  if (entries.length === 0 || entries.some((entry) => !isGitProvider(entry.location.providerId)))
    return false;
  if (GIT_SELECTION_ACTION_IDS.has(actionId)) return true;
  return entries.length === 1 && entries[0]?.kind !== 'directory';
}

/** Context the frontend uses to advise which registered commands can run. */
export interface CommandAvailabilityContext {
  readonly selectedEntries: readonly EntrySummary[];
  readonly locationWritable: boolean;
  readonly clipboardHasEntries: boolean;
  readonly openTerminalSupported: boolean;
  /** Whether the folder shown is inside a git working tree (task 0526). */
  readonly inGitRepository?: boolean;
  /** Browser-server host: files move between the person's computer and the server (task 0527). */
  readonly browserTransferSupported?: boolean;
  /**
   * Whether the current location's provider advertises the `CHECKSUM`
   * capability (spec §6, task 0077). Defaults to `true` so existing callers
   * that predate checksums keep their behaviour.
   */
  readonly checksumSupported?: boolean;
  /** Whether the active pane has a directory to scan for duplicates. */
  readonly hasActiveLocation?: boolean;
  readonly cursorEntry?: EntrySummary;
  readonly plugins?: readonly PluginDescriptor[];
}

export interface AvailableAction {
  readonly action: ActionDescriptor;
  readonly available: boolean;
  readonly reason?: string;
  /**
   * Unavailable because the selection can never be what the action works on (a folder for
   * Play, a text file for Compare): the menu leaves it out rather than showing it greyed out.
   */
  readonly hidden?: boolean;
}

const LOCATION_ACTION_IDS = new Set([
  'core.createDirectory',
  'core.newFromTemplate',
  'core.paste',
  'core.refresh',
  'core.openTerminal',
  'core.openTerminalWith',
  'core.uploadFiles',
  'core.uploadFolder',
  'core.cleanupReport',
]);

const BROWSER_TRANSFER_ACTION_IDS = new Set([
  'core.uploadFiles',
  'core.uploadFolder',
  'core.downloadToComputer',
]);

const SELECTION_ACTION_IDS = new Set([
  'core.open',
  'core.view',
  'core.edit',
  'core.openWith',
  'core.lightbox',
  'core.quickLook',
  'core.revealInSystemFileManager',
  'core.downloadNow',
  'core.freeLocalSpace',
  'core.keepDownloaded',
  'core.downloadToComputer',
  'core.findSimilar',
  'core.copy',
  'core.move',
  'core.rename',
  'core.createLink',
  'core.trash',
  'core.delete',
  'core.copyName',
  'core.copyPath',
  'core.copyRelativePath',
  'core.pack',
  'core.moveToArchive',
  'core.extract',
  'core.editFinderTags',
  'core.editColorTags',
  'core.editSpotlightComment',
  'core.uninstallApplication',
  'core.documentSummary',
  ...MEDIA_QUEUE_ACTIONS.filter((action) => action.inContextMenu).map((action) => action.id),
  SAVE_PLAYLIST_ACTION_ID,
  EDIT_IMAGE_METADATA_ACTION_ID,
  COMPRESS_COMICS_ACTION_ID,
  SHOW_ON_MAP_ACTION_ID,
  CONVERT_GEO_ACTION_ID,
  MINIFY_GEO_ACTION_ID,
  SPLIT_FILE_ACTION_ID,
  COMBINE_FILES_ACTION_ID,
  COMPARE_FILES_ACTION_ID,
  RESOLVE_CONFLICTS_ACTION_ID,
  JSONL_INDEX_ACTION_ID,
  SKOS_IMPORT_ACTION_ID,
  ...GIT_ACTION_IDS,
]);

/**
 * Context-menu sections for a selection: open/inspect, clipboard, organise, archive, then the
 * removal actions last so destructive items are never sandwiched between routine ones.
 */
/**
 * The actions of the context menu's "New" submenu (task 0312). They are offered beside a selection
 * too, so the menu can create something in the pane's folder when the pane is full of files.
 */
export const CONTEXT_NEW_ACTION_IDS: ReadonlySet<string> = new Set([
  'core.createDirectory',
  'core.newFromTemplate',
]);

const CONTEXT_MENU_SELECTION_GROUPS: readonly (readonly string[])[] = [
  [
    'core.open',
    'core.view',
    'core.edit',
    'core.openWith',
    'core.lightbox',
    'core.quickLook',
    'core.revealInSystemFileManager',
    'core.downloadNow',
    'core.freeLocalSpace',
    'core.keepDownloaded',
    'core.downloadToComputer',
  ],
  ['core.createDirectory', 'core.newFromTemplate'],
  ['client.play', 'client.playNext', 'client.addToQueue', SAVE_PLAYLIST_ACTION_ID],
  ['core.copyName', 'core.copyPath', 'core.copyRelativePath'],
  [
    'core.rename',
    'core.copy',
    'core.move',
    'core.createLink',
    'core.documentSummary',
    JSONL_INDEX_ACTION_ID,
    SKOS_IMPORT_ACTION_ID,
  ],
  ['core.editFinderTags', 'core.editColorTags', 'core.editSpotlightComment'],
  ['core.pack', 'core.moveToArchive', 'core.extract'],
  [
    SHOW_ON_MAP_ACTION_ID,
    EDIT_IMAGE_METADATA_ACTION_ID,
    CONVERT_GEO_ACTION_ID,
    MINIFY_GEO_ACTION_ID,
  ],
  [
    COMPARE_FILES_ACTION_ID,
    RESOLVE_CONFLICTS_ACTION_ID,
    SPLIT_FILE_ACTION_ID,
    COMBINE_FILES_ACTION_ID,
  ],
  GIT_ACTION_IDS,
  ['core.trash', 'core.delete', 'core.uninstallApplication'],
];

const CONTEXT_MENU_SELECTION_ORDER = new Map(
  CONTEXT_MENU_SELECTION_GROUPS.flat().map((actionId, index) => [actionId, index] as const),
);

/** Section index used to separate context-menu groups; unknown actions share a final section. */
export function contextMenuGroup(actionId: string): number {
  const group = CONTEXT_MENU_SELECTION_GROUPS.findIndex((ids) => ids.includes(actionId));
  return group < 0 ? CONTEXT_MENU_SELECTION_GROUPS.length : group;
}

/** Actions whose effect cannot be undone from Trash; rendered with danger emphasis. */
export const DESTRUCTIVE_CONTEXT_ACTION_IDS: ReadonlySet<string> = new Set([
  'core.delete',
  'core.uninstallApplication',
]);

const PARENT_ENTRY_ACTION_IDS = new Set(['core.copyPath', 'core.copyRelativePath']);

// `core.trash` is deliberately excluded: unlike rename/move/permanent-delete,
// trashing is reversible and requires no `overrideReadOnly` escape hatch, so
// read-only selected entries stay trashable (task 0043).
const WRITE_SELECTION_ACTION_IDS = new Set(['core.rename', 'core.move', 'core.delete']);

function unavailable(action: ActionDescriptor, reason: string): AvailableAction {
  return { action, available: false, reason };
}

/** Unavailable for a type the selection does not have: left out of the menu (task 0312 follow-up). */
function notForThisSelection(action: ActionDescriptor, reason: string): AvailableAction {
  return { action, available: false, reason, hidden: true };
}

/**
 * The submenu a context-menu action lives in, or `undefined` for the top level. The everyday
 * actions (open, copy path, rename, copy, move, trash, delete) stay at the top level.
 */
export function contextSubmenuFor(actionId: string): ContextSubmenuId | undefined {
  return CONTEXT_SUBMENU_BY_ACTION.get(actionId);
}

export type ContextSubmenuId = 'media' | 'archive' | 'tools' | 'tags' | 'git';

const CONTEXT_SUBMENU_BY_ACTION: ReadonlyMap<string, ContextSubmenuId> = new Map([
  ['client.play', 'media'],
  ['client.playNext', 'media'],
  ['client.addToQueue', 'media'],
  [SAVE_PLAYLIST_ACTION_ID, 'media'],
  [SHOW_ON_MAP_ACTION_ID, 'media'],
  [EDIT_IMAGE_METADATA_ACTION_ID, 'media'],
  [COMPRESS_COMICS_ACTION_ID, 'archive'],
  ['core.pack', 'archive'],
  ['core.showTrash', 'tools'],
  ['core.lightbox', 'tools'],
  ['core.quickLook', 'tools'],
  ['core.revealInSystemFileManager', 'tools'],
  ['core.createLink', 'tools'],
  ['core.editFinderTags', 'tags'],
  ['core.editColorTags', 'tags'],
  ['core.editSpotlightComment', 'tags'],
  ['core.moveToArchive', 'archive'],
  ['core.extract', 'archive'],
  ['core.documentSummary', 'tools'],
  [COMPARE_FILES_ACTION_ID, 'tools'],
  [RESOLVE_CONFLICTS_ACTION_ID, 'tools'],
  [SPLIT_FILE_ACTION_ID, 'tools'],
  [COMBINE_FILES_ACTION_ID, 'tools'],
  [JSONL_INDEX_ACTION_ID, 'tools'],
  [SKOS_IMPORT_ACTION_ID, 'tools'],
  [CONVERT_GEO_ACTION_ID, 'tools'],
  [MINIFY_GEO_ACTION_ID, 'tools'],
  ...GIT_ACTION_IDS.map((actionId) => [actionId, 'git'] as const),
]);

export function svgoRequiresLocalFile(pluginId: string, entry: EntrySummary | undefined): boolean {
  return (
    pluginId === 'procyon.svgo' &&
    entry !== undefined &&
    (entry.location.providerId !== 'local' || !entry.location.uri.startsWith('file://'))
  );
}

/** Most cloud data one "Download Now" selection may fetch at once (task 0164, phase 2). */
const BULK_DOWNLOAD_LIMIT_BYTES = 2 * 1024 ** 3;

/**
 * Evaluates the registry requirements plus client-only context that the
 * backend re-validates when a command reaches its operation endpoint.
 */
export function evaluateActionAvailability(
  action: ActionDescriptor,
  context: CommandAvailabilityContext,
): AvailableAction {
  const requirements = action.contextRequirements;
  if (requirements.featureAvailable === false) {
    // Finder tags and Spotlight comments are macOS-only: elsewhere they are left out of the menu
    // instead of shown greyed out beside Procyon's own tags.
    if (action.id === 'core.editFinderTags' || action.id === 'core.editSpotlightComment')
      return notForThisSelection(action, t('availability', 'notAvailableYet'));
    return unavailable(action, t('availability', 'notAvailableYet'));
  }
  const panelPlugin = context.plugins?.find((plugin) => plugin.spaPanel?.actionId === action.id);
  if (panelPlugin?.spaPanel !== undefined) {
    const panel = panelPlugin.spaPanel;
    const entry = context.cursorEntry;
    if (svgoRequiresLocalFile(panelPlugin.id, entry))
      return unavailable(action, t('availability', 'svgoLocalFilesOnly'));
    const extension = entry?.name.split('.').at(-1)?.toLowerCase();
    if (
      !panelPlugin.enabled ||
      entry?.kind !== 'file' ||
      extension === undefined ||
      (panel.extensions.length > 0 && !panel.extensions.includes(extension))
    )
      return unavailable(action, t('availability', 'selectFiles'));
    return { action, available: true };
  }
  if (requirements.requiresSingleSelection && context.selectedEntries.length !== 1) {
    return unavailable(action, t('availability', 'selectExactlyOne'));
  }
  if (requirements.requiresSelection && context.selectedEntries.length === 0) {
    return unavailable(action, t('availability', 'selectFirst'));
  }
  const soleSelectedEntry =
    context.selectedEntries.length === 1 ? context.selectedEntries[0] : undefined;
  if (
    action.id === 'core.extract' &&
    soleSelectedEntry !== undefined &&
    // Extraction reads a local file; archives nested inside another archive are browse-only.
    (soleSelectedEntry.location.providerId !== 'local' ||
      archiveRootForEntry(soleSelectedEntry) === undefined)
  ) {
    return notForThisSelection(action, t('availability', 'selectArchive'));
  }
  if (BROWSER_TRANSFER_ACTION_IDS.has(action.id) && context.browserTransferSupported !== true) {
    // Desktop hosts drag files in and out natively; the actions only exist for a browser.
    return notForThisSelection(action, t('availability', 'browserOnly'));
  }
  if (
    (action.id === 'core.openTerminal' || action.id === 'core.openTerminalWith') &&
    !context.openTerminalSupported
  ) {
    return unavailable(action, t('availability', 'terminalUnsupported'));
  }
  if (
    action.id === 'core.uninstallApplication' &&
    (soleSelectedEntry === undefined || !soleSelectedEntry.name.toLowerCase().endsWith('.app'))
  ) {
    return notForThisSelection(action, t('availability', 'selectApplication'));
  }
  if (
    action.id === 'core.quickLook' &&
    (soleSelectedEntry?.kind !== 'file' ||
      soleSelectedEntry.location.providerId !== 'local' ||
      !soleSelectedEntry.location.uri.startsWith('file://'))
  ) {
    return unavailable(action, t('availability', 'quickLookLocalFilesOnly'));
  }
  // Checksums and duplicate detection both stream file contents through the
  // provider, so both need `CHECKSUM` (spec §6, task 0077).
  if (
    (action.id === 'core.calculateChecksum' || action.id === 'core.findDuplicates') &&
    context.checksumSupported === false
  ) {
    return unavailable(action, t('availability', 'checksumsUnsupported'));
  }
  if (
    action.id === 'core.calculateChecksum' &&
    !context.selectedEntries.some((entry) => entry.kind === 'file')
  ) {
    return unavailable(action, t('availability', 'selectFiles'));
  }
  if (action.id === 'core.downloadNow') {
    // Only cloud placeholders are downloadable; a selection that reports no availability at all
    // (not a cloud location) leaves the action out of the menu.
    const reported = context.selectedEntries.filter((entry) => entry.availability !== undefined);
    if (reported.length === 0) return notForThisSelection(action, t('availability', 'selectFiles'));
    const online = reported.filter(
      (entry) => entry.availability === 'onlineOnly' || entry.availability === 'downloading',
    );
    if (online.length === 0)
      return notForThisSelection(action, t('availability', 'alreadyOnDevice'));
    const bytes = online.reduce((total, entry) => total + (entry.size ?? 0), 0);
    if (bytes > BULK_DOWNLOAD_LIMIT_BYTES)
      return unavailable(action, t('availability', 'downloadTooLarge'));
  }
  if (action.id === 'core.freeLocalSpace') {
    // Only a cloud file whose content is on this device has a copy to free (task 0164, phase 3).
    const reported = context.selectedEntries.filter((entry) => entry.availability !== undefined);
    if (reported.length === 0) return notForThisSelection(action, t('availability', 'selectFiles'));
    if (!reported.some((entry) => entry.availability === 'localEvictable'))
      return notForThisSelection(action, t('availability', 'notFreeable'));
  }
  if (action.id === 'core.keepDownloaded') {
    // Keeping a file is a OneDrive Files On-Demand action; other cloud services have none here.
    const clouded = context.selectedEntries.filter((entry) => entry.cloudProvider !== undefined);
    if (clouded.length === 0) return notForThisSelection(action, t('availability', 'selectFiles'));
    if (!clouded.some((entry) => entry.cloudProvider === 'oneDrive'))
      return notForThisSelection(action, t('availability', 'notOneDrive'));
  }
  if (action.id === JSONL_INDEX_ACTION_ID) {
    if (soleSelectedEntry === undefined || !isJsonlFile(soleSelectedEntry))
      return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (action.id === SKOS_IMPORT_ACTION_ID) {
    if (soleSelectedEntry === undefined || !isSkosCandidate(soleSelectedEntry))
      return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (
    (action.id === 'core.documentSummary' || action.id === 'core.findSimilar') &&
    soleSelectedEntry?.kind !== 'file'
  ) {
    return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (
    (MEDIA_QUEUE_ACTION_IDS.has(action.id) ||
      (action.id === SAVE_PLAYLIST_ACTION_ID && context.selectedEntries.length > 0)) &&
    !hasPlayableSelection(context.selectedEntries)
  ) {
    return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (
    action.id === SHOW_ON_MAP_ACTION_ID &&
    context.selectedEntries.length > 0 &&
    !context.selectedEntries.some((entry) => entry.kind === 'directory' || isGeoCandidate(entry))
  ) {
    return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (
    (action.id === CONVERT_GEO_ACTION_ID || action.id === MINIFY_GEO_ACTION_ID) &&
    !context.selectedEntries.some(isConvertibleGeoFile)
  ) {
    return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (GIT_ACTION_IDS.includes(action.id) && !gitActionApplies(action.id, context)) {
    return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (
    action.id === COMPARE_FILES_ACTION_ID &&
    context.selectedEntries.length > 0 &&
    (context.selectedEntries.length > 2 || !context.selectedEntries.every(isSplittable))
  ) {
    return notForThisSelection(action, t('fileDiff', 'selectTwoFiles'));
  }
  if (
    action.id === RESOLVE_CONFLICTS_ACTION_ID &&
    context.selectedEntries.length > 0 &&
    (context.selectedEntries.length > 1 || !context.selectedEntries.every(isSplittable))
  ) {
    return notForThisSelection(action, t('fileDiff', 'selectOneFile'));
  }
  if (
    action.id === SPLIT_FILE_ACTION_ID &&
    context.selectedEntries.length > 0 &&
    !context.selectedEntries.some(isSplittable)
  ) {
    return notForThisSelection(action, t('availability', 'selectFiles'));
  }
  if (
    action.id === COMBINE_FILES_ACTION_ID &&
    context.selectedEntries.length > 0 &&
    !context.selectedEntries.some(isCombinablePart)
  ) {
    return notForThisSelection(action, t('splitCombine', 'noParts'));
  }
  if (
    action.id === EDIT_IMAGE_METADATA_ACTION_ID &&
    !context.selectedEntries.some(isMetadataEditable)
  ) {
    return notForThisSelection(action, t('imageEdit', 'noEditableImages'));
  }
  if (
    action.id === COMPRESS_COMICS_ACTION_ID &&
    context.selectedEntries.length > 0 &&
    !context.selectedEntries.some(isComicEntry)
  ) {
    return notForThisSelection(action, t('comicCompression', 'noComics'));
  }
  if (action.id === 'core.findDuplicates' && context.hasActiveLocation === false) {
    return unavailable(action, t('availability', 'openDirectoryFirst'));
  }
  if (
    (action.id === 'core.createDirectory' ||
      action.id === 'core.newFromTemplate' ||
      action.id === 'core.paste') &&
    !context.locationWritable
  ) {
    return unavailable(action, t('availability', 'locationReadOnly'));
  }
  if (action.id === 'core.paste' && !context.clipboardHasEntries) {
    return unavailable(action, t('availability', 'clipboardEmpty'));
  }
  if (
    WRITE_SELECTION_ACTION_IDS.has(action.id) &&
    context.selectedEntries.some((entry) => entry.readOnly)
  ) {
    return unavailable(action, t('availability', 'selectionReadOnly'));
  }
  return { action, available: true };
}

/** Evaluates all registry actions with the same pure predicate. */
export function availableActions(
  actions: readonly ActionDescriptor[],
  context: CommandAvailabilityContext,
): readonly AvailableAction[] {
  return actions.map((action) => evaluateActionAvailability(action, context));
}

/** Selects the registered actions appropriate for a directory-table context menu. */
export function menuActionsForContext(
  actions: readonly ActionDescriptor[],
  context: CommandAvailabilityContext,
): readonly AvailableAction[] {
  if (context.selectedEntries.length === 1 && isParentEntry(context.selectedEntries[0]?.id)) {
    return availableActions(
      actions.filter((action) => PARENT_ENTRY_ACTION_IDS.has(action.id)),
      context,
    );
  }
  const selected = context.selectedEntries.length > 0;
  const matchingActions = actions.filter((action) =>
    selected
      ? SELECTION_ACTION_IDS.has(action.id) || CONTEXT_NEW_ACTION_IDS.has(action.id)
      : LOCATION_ACTION_IDS.has(action.id),
  );
  if (selected) {
    matchingActions.sort(
      (left, right) =>
        (CONTEXT_MENU_SELECTION_ORDER.get(left.id) ?? Number.MAX_SAFE_INTEGER) -
        (CONTEXT_MENU_SELECTION_ORDER.get(right.id) ?? Number.MAX_SAFE_INTEGER),
    );
  }
  return availableActions(matchingActions, context);
}
