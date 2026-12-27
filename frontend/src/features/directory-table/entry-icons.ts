import type m from 'mithril';
import {
  archiveIcon,
  audioIcon,
  fileIcon,
  folderIcon,
  type IconAttrs,
  imageIcon,
  lockedFileIcon,
  pdfIcon,
  symlinkIcon,
  vaultFolderIcon,
  videoIcon,
} from '../../components/icons';
import type { EntryKind, EntrySummary } from '../../models';

/** Renders an icon for a resolved entry kind/extension; same shape as the `icons.ts` helpers. */
export type EntryIconRenderer = (attrs?: IconAttrs) => m.Children;

/**
 * Themeable icon-resolution registry (task 0085).
 *
 * A theme or plugin package can import {@link entryIconRegistry} directly
 * and mutate its maps (`.set` to add/replace, `.delete` to remove) to
 * customize the directory table's glyphs without editing `directory-table.ts`.
 */
export interface EntryIconRegistry {
  /** Icon for `directory`/`symlink`/`file` entries, before any extension/MIME match. */
  readonly kindIcons: Map<EntryKind, EntryIconRenderer>;
  /** Icon for `directory` entries, keyed by exact folder name, matched before kind fallback. */
  readonly folderNameIcons: Map<string, EntryIconRenderer>;
  /** Icon for `file` entries, keyed by lowercased extension without the leading dot. */
  readonly extensionIcons: Map<string, EntryIconRenderer>;
  /** Icon for `file` entries, keyed by exact file name, matched before {@link extensionIcons}. */
  readonly fileNameIcons: Map<string, EntryIconRenderer>;
  /** Icon for `file` entries with no extension match, keyed by a MIME type prefix (e.g. `image/`). */
  readonly mimePrefixIcons: Map<string, EntryIconRenderer>;
}

/** Extensions rendered as images by the icon registry and the preview/viewer features. */
export const IMAGE_EXTENSIONS = ['png', 'jpg', 'jpeg', 'gif', 'webp', 'bmp', 'svg', 'avif', 'ico'];
const ARCHIVE_EXTENSIONS = [
  'zip',
  'tar',
  'gz',
  'tgz',
  'rar',
  '7z',
  'bz2',
  'xz',
  'zst',
  'lz4',
  'lzma',
  'deb',
  'rpm',
  'cab',
  'cpio',
];
/** Extensions rendered as audio by the icon registry and the preview/viewer features. */
export const AUDIO_EXTENSIONS = ['mp3', 'wav', 'flac', 'ogg', 'm4a', 'aac'];
/** Extensions rendered as video by the icon registry and the F3 viewer. */
export const VIDEO_EXTENSIONS = ['mp4', 'mov', 'avi', 'mkv', 'webm', 'm4v'];
const PDF_EXTENSIONS = ['pdf'];

function registerAll(
  map: Map<string, EntryIconRenderer>,
  keys: readonly string[],
  renderer: EntryIconRenderer,
): void {
  for (const key of keys) {
    map.set(key, renderer);
  }
}

/** The files that make a folder a Cryptomator vault (task 0535). */
const VAULT_FILES = ['vault.cryptomator', 'masterkey.cryptomator'];

/** Folder URIs known to hold a vault; an icon theme names their icon after the vault's file. */
let vaultFolders: ReadonlySet<string> = new Set();

export function setVaultFolders(uris: readonly string[]): void {
  vaultFolders = new Set(uris);
}

export function isKnownVaultFolder(uri: string): boolean {
  return vaultFolders.has(uri);
}

function isVaultFolder(entry: EntrySummary): boolean {
  return iconKind(entry) === 'directory' && vaultFolders.has(entry.location.uri);
}

/** Builds a fresh, independently mutable copy of the built-in default registry. */
export function createDefaultEntryIconRegistry(): EntryIconRegistry {
  const extensionIcons = new Map<string, EntryIconRenderer>();
  registerAll(extensionIcons, IMAGE_EXTENSIONS, imageIcon);
  registerAll(extensionIcons, ARCHIVE_EXTENSIONS, archiveIcon);
  registerAll(extensionIcons, AUDIO_EXTENSIONS, audioIcon);
  registerAll(extensionIcons, VIDEO_EXTENSIONS, videoIcon);
  registerAll(extensionIcons, PDF_EXTENSIONS, pdfIcon);
  // The vault (`*.toml.age`, task 0555) and anything else encrypted with `age`.
  extensionIcons.set('age', lockedFileIcon);

  const mimePrefixIcons = new Map<string, EntryIconRenderer>([
    ['image/', imageIcon],
    ['audio/', audioIcon],
    ['video/', videoIcon],
    ['application/pdf', pdfIcon],
    ['application/zip', archiveIcon],
  ]);

  const kindIcons = new Map<EntryKind, EntryIconRenderer>([
    ['directory', folderIcon],
    ['symlink', symlinkIcon],
    ['file', fileIcon],
  ]);

  return {
    kindIcons,
    folderNameIcons: new Map<string, EntryIconRenderer>(),
    extensionIcons,
    fileNameIcons: new Map<string, EntryIconRenderer>(
      VAULT_FILES.map((name) => [name, lockedFileIcon]),
    ),
    mimePrefixIcons,
  };
}

/**
 * The shared icon registry consumed by `directory-table.ts`. This is the
 * hard theme-extension point required by task 0085: replace or extend the
 * built-in icon set by mutating this singleton's maps at startup, e.g.
 * `entryIconRegistry.extensionIcons.set('psd', myPsdIcon)`.
 */
export const entryIconRegistry: EntryIconRegistry = createDefaultEntryIconRegistry();

/** Whether an entry has a more specific themed icon than its kind-level fallback. */
export function hasSpecificEntryIcon(
  entry: EntrySummary,
  registry: EntryIconRegistry = entryIconRegistry,
): boolean {
  const kind = iconKind(entry);
  const defaultKindRenderer =
    kind === 'directory' ? folderIcon : kind === 'symlink' ? symlinkIcon : fileIcon;
  if ((registry.kindIcons.get(kind) ?? fileIcon) !== defaultKindRenderer) return true;
  if (kind === 'directory') {
    if (isVaultFolder(entry)) return true;
    if (registry.folderNameIcons.has(entry.name)) return true;
    const lowerName = entry.name.toLowerCase();
    return lowerName !== entry.name && registry.folderNameIcons.has(lowerName);
  }
  if (kind !== 'file') return false;
  if (registry.fileNameIcons.has(entry.name)) return true;
  const lowerName = entry.name.toLowerCase();
  if (lowerName !== entry.name && registry.fileNameIcons.has(lowerName)) return true;
  const extension = entry.extension?.toLowerCase();
  if (extension !== undefined && registry.extensionIcons.has(extension)) return true;
  return (
    entry.mimeType !== undefined &&
    [...registry.mimePrefixIcons.keys()].some((prefix) => entry.mimeType?.startsWith(prefix))
  );
}

/** Restores `registry` to the built-in generic icon set, undoing any installed theme plugin. */
export function restoreDefaultIconTheme(registry: EntryIconRegistry = entryIconRegistry): void {
  const defaults = createDefaultEntryIconRegistry();
  registry.kindIcons.clear();
  for (const [kind, renderer] of defaults.kindIcons) {
    registry.kindIcons.set(kind, renderer);
  }
  registry.folderNameIcons.clear();
  registry.extensionIcons.clear();
  for (const [extension, renderer] of defaults.extensionIcons) {
    registry.extensionIcons.set(extension, renderer);
  }
  registry.fileNameIcons.clear();
  for (const [name, renderer] of defaults.fileNameIcons) {
    registry.fileNameIcons.set(name, renderer);
  }
  registry.mimePrefixIcons.clear();
  for (const [prefix, renderer] of defaults.mimePrefixIcons) {
    registry.mimePrefixIcons.set(prefix, renderer);
  }
}

/** The `iconKey` the backend gives a symlink whose target is a folder (`FOLDER_LINK_ICON_KEY`). */
export const FOLDER_LINK_ICON_KEY = 'folder-link';

/** Whether `entry` is a link to a folder: drawn like a folder (the link badge is kept). */
export function isFolderLink(entry: EntrySummary): boolean {
  return entry.kind === 'symlink' && entry.iconKey === FOLDER_LINK_ICON_KEY;
}

/** The kind that decides an entry's icon: a folder link looks like the folder it points at. */
function iconKind(entry: EntrySummary): EntryKind {
  return isFolderLink(entry) ? 'directory' : entry.kind;
}

/** Resolves the icon renderer for `entry` against `registry` (defaults to the shared singleton). */
export function resolveEntryIcon(
  entry: EntrySummary,
  registry: EntryIconRegistry = entryIconRegistry,
): EntryIconRenderer {
  const kind = iconKind(entry);
  if (kind !== 'file') {
    if (kind === 'directory') {
      if (isVaultFolder(entry)) {
        return registry.folderNameIcons.get('vault.cryptomator') ?? vaultFolderIcon;
      }
      const byFolderName = registry.folderNameIcons.get(entry.name);
      if (byFolderName !== undefined) return byFolderName;
      const byFolderNameLower = registry.folderNameIcons.get(entry.name.toLowerCase());
      if (byFolderNameLower !== undefined) return byFolderNameLower;
    }
    return registry.kindIcons.get(kind) ?? fileIcon;
  }
  const byFileName = registry.fileNameIcons.get(entry.name);
  if (byFileName !== undefined) {
    return byFileName;
  }
  const byFileNameLower = registry.fileNameIcons.get(entry.name.toLowerCase());
  if (byFileNameLower !== undefined) {
    return byFileNameLower;
  }
  const extension = entry.extension?.toLowerCase();
  const byExtension = extension === undefined ? undefined : registry.extensionIcons.get(extension);
  if (byExtension !== undefined) {
    return byExtension;
  }
  if (entry.mimeType !== undefined) {
    for (const [prefix, renderer] of registry.mimePrefixIcons) {
      if (entry.mimeType?.startsWith(prefix)) {
        return renderer;
      }
    }
  }
  return registry.kindIcons.get('file') ?? fileIcon;
}

/** Renders the themed icon shown ahead of the entry name in the directory table. */
export function entryIcon(entry: EntrySummary, attrs?: IconAttrs): m.Children {
  const renderer = resolveEntryIcon(entry);
  return renderer(
    iconKind(entry) === 'directory' && renderer === folderIcon
      ? {
          ...attrs,
          className: [attrs?.className, 'fm-default-folder-icon'].filter(Boolean).join(' '),
        }
      : attrs,
  );
}
