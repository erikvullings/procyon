import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import { t } from '../../i18n';
import type { EditorConfig, EntrySummary } from '../../models';
import {
  type EditableLanguage,
  editableLanguageForExtension,
  loadLanguage,
} from './editor-language';
import { type Indentation, resolveIndentation } from './indentation';
import { lineRange } from './link-actions';
import { type DetectedLink, detectLinkAt } from './link-detection';
import { safeMarkdownHtml } from './markdown-preview';
import { prepareForSave } from './save-format';

/** Above this the editor warns, and skips work that runs over the whole text on every change. */
export const LARGE_FILE_BYTES = 5 * 1024 * 1024;

export type FileEditorState =
  | { readonly status: 'loading'; readonly entry: EntrySummary }
  | { readonly status: 'error'; readonly entry: EntrySummary; readonly message: string }
  | {
      readonly status: 'ready';
      readonly entry: EntrySummary;
      readonly language: EditableLanguage;
      readonly content: string;
      readonly savedContent: string;
      readonly revision: string;
      /** How the file is stored (task 0503): saved back the same way unless converted. */
      readonly encoding?: string;
      readonly lineEnding?: 'lf' | 'crlf' | 'cr';
      readonly byteOrderMark?: boolean;
      /** What `.editorconfig` asks of this file (task 0512). */
      readonly editorConfig?: EditorConfig;
      readonly indentation?: Indentation;
      /** The file is big enough for editing to be slow. */
      readonly large?: boolean;
      readonly dirty: boolean;
      readonly saving: boolean;
      readonly previewHtml?: string;
      readonly previewVisible: boolean;
      /** Soft-wraps long lines instead of scrolling sideways; remembered across editors. */
      readonly lineWrap?: boolean;
      readonly conflict: boolean;
      readonly closePending: boolean;
      /** The GeoJSON map editor replaces the text view (task 0278). */
      readonly mapMode?: boolean;
      /** Range selected when the file opened at a line (task 0271). */
      readonly initialSelection?: { readonly from: number; readonly to: number };
      readonly error?: string;
    };

export interface FileEditorController {
  setContent(content: string): void;
  save(overwrite?: boolean, destinationUri?: string): Promise<boolean>;
  reload(): Promise<void>;
  /** Re-reads the file decoded in the encoding the person picked; discards no edits (needs a clean editor). */
  setEncoding(label: string): Promise<void>;
  /** Saves the text as UTF-8 without a byte order mark, keeping its line endings. */
  saveAsUtf8(): Promise<boolean>;
  formatJson(): void;
  togglePreview(): void;
  /** Turns soft line wrapping on or off (remembered for the next editor). */
  toggleLineWrap(): void;
  /** Switches a GeoJSON file between the text editor and the map editor (task 0278). */
  toggleMapMode(): void;
  requestClose(): boolean;
  cancelClose(): void;
  /** Records the caret position, so actions can act on the path or URL under it (task 0271). */
  setCursor(offset: number): void;
  /** The path or URL under the caret, if any. */
  linkAtCursor(): DetectedLink | undefined;
  dispose(): void;
}

/** The same file as `entry`, now at `uri` (a Save As). */
function entryAt(entry: EntrySummary, uri: string): EntrySummary {
  const segment = uri.replace(/\/+$/u, '').split('/').pop() ?? uri;
  let name = segment;
  try {
    name = decodeURIComponent(segment);
  } catch {
    // Typed by hand and not an escape sequence: shown as written.
  }
  const dot = name.lastIndexOf('.');
  const { extension: _extension, ...rest } = entry;
  return {
    ...rest,
    id: uri,
    name,
    location: { ...entry.location, uri },
    ...(dot > 0 ? { extension: name.slice(dot + 1) } : {}),
  };
}

/** The stable rejection reason (or error code) a backend failure carries, when it has one. */
export function failureReason(error: unknown): string | undefined {
  if (typeof error !== 'object' || error === null) return undefined;
  const { code, details } = error as { code?: unknown; details?: unknown };
  const reason = (details as { reason?: unknown } | null | undefined)?.reason;
  if (typeof reason === 'string') return reason;
  return typeof code === 'string' ? code : undefined;
}

function loadErrorMessage(error: unknown): string {
  const reason = failureReason(error);
  return reason === 'editorBinaryFile' || reason === 'editorNotUtf8'
    ? t('editor', 'binaryNotEditable')
    : t('editor', 'unableToLoad');
}

export function createFileEditorController(options: {
  client: Pick<WorkspaceClient, 'loadEditableFile' | 'saveEditableFile'>;
  entry: EntrySummary;
  /** One-based line to select when the file first loads (task 0271). */
  initialLine?: number;
  update: (state: FileEditorState) => void;
}): FileEditorController {
  const language = editableLanguageForExtension(options.entry.extension, options.entry.name);
  /** The file being edited; a Save As moves it to the copy. */
  let entry = options.entry;
  let state: FileEditorState = { status: 'loading', entry };
  let disposed = false;
  let request: AbortController | undefined;
  let previewTimer: ReturnType<typeof setTimeout> | undefined;
  let cursorOffset = 0;
  /** Bumped by every load, so a save that outlives its document does not touch the new one. */
  let generation = 0;
  const publish = (next: FileEditorState) => {
    state = next;
    if (!disposed) options.update(next);
  };
  const schedulePreview = () => {
    if (previewTimer !== undefined) clearTimeout(previewTimer);
    if (state.status !== 'ready' || state.language !== 'markdown') return;
    if (state.large === true && !state.previewVisible) return;
    previewTimer = setTimeout(() => {
      if (state.status === 'ready')
        publish({ ...state, previewHtml: safeMarkdownHtml(state.content) });
    }, 150);
  };
  const selectionPatch = (content: string) => {
    const initialSelection =
      options.initialLine === undefined ? undefined : lineRange(content, options.initialLine);
    return initialSelection === undefined ? {} : { initialSelection };
  };
  const reload = async (encoding?: string) => {
    request?.abort();
    request = new AbortController();
    generation += 1;
    publish({ status: 'loading', entry });
    try {
      // The parser is fetched alongside, so the text appears already coloured.
      const [loaded] = await Promise.all([
        options.client.loadEditableFile(
          { location: entry.location, ...(encoding === undefined ? {} : { encoding }) },
          request.signal,
        ),
        loadLanguage(language).catch(() => undefined),
      ]);
      const editorConfig = loaded.editorConfig ?? undefined;
      const large = loaded.size > LARGE_FILE_BYTES;
      const lineEnding = editorConfig?.endOfLine ?? loaded.lineEnding;
      publish({
        status: 'ready',
        entry,
        language,
        content: loaded.content,
        savedContent: loaded.content,
        revision: loaded.revision,
        encoding: loaded.encoding,
        lineEnding,
        byteOrderMark: loaded.byteOrderMark,
        ...(editorConfig === undefined ? {} : { editorConfig }),
        indentation: resolveIndentation(loaded.content, editorConfig),
        ...(large ? { large } : {}),
        dirty: false,
        saving: false,
        previewVisible: false,
        lineWrap: storedLineWrap(language),
        ...(language === 'markdown' && !large
          ? { previewHtml: safeMarkdownHtml(loaded.content) }
          : {}),
        conflict: false,
        closePending: false,
        ...selectionPatch(loaded.content),
      });
    } catch (error: unknown) {
      publish({
        status: 'error',
        entry,
        message: loadErrorMessage(error),
      });
    }
  };
  const setContent = (content: string) => {
    if (state.status !== 'ready') return;
    const { error: _error, ...current } = state;
    publish({ ...current, content, dirty: content !== state.savedContent });
    schedulePreview();
  };
  const save = async (overwrite = false, destinationUri?: string, asUtf8 = false) => {
    if (state.status !== 'ready' || state.saving) return false;
    const { error: _error, ...current } = state;
    const content = prepareForSave(state.content, state.editorConfig);
    const snapshot = { ...current, content, dirty: content !== state.savedContent };
    const saving = generation;
    publish({ ...snapshot, saving: true });
    /** The state as it is now: the person keeps typing while a save is in flight. */
    const latest = () => (saving === generation && state.status === 'ready' ? state : undefined);
    try {
      const result = await options.client.saveEditableFile({
        location: snapshot.entry.location,
        ...(destinationUri === undefined
          ? {}
          : { destination: { ...snapshot.entry.location, uri: destinationUri } }),
        content,
        ...(asUtf8
          ? { encoding: 'utf-8', byteOrderMark: false }
          : {
              ...(snapshot.encoding === undefined ? {} : { encoding: snapshot.encoding }),
              byteOrderMark: snapshot.byteOrderMark === true,
            }),
        ...(snapshot.lineEnding === undefined ? {} : { lineEnding: snapshot.lineEnding }),
        expectedRevision: snapshot.revision,
        overwriteConflict: overwrite,
      });
      const now = latest();
      if (now !== undefined) {
        const dirty = now.content !== content;
        // The revision is the copy's, so the editor follows it: paired with the original it
        // would let a later "Overwrite" clobber the change that caused the conflict.
        if (destinationUri !== undefined) entry = entryAt(snapshot.entry, destinationUri);
        publish({
          ...now,
          entry,
          ...(asUtf8 ? { encoding: 'utf-8', byteOrderMark: false } : {}),
          revision: result.revision,
          savedContent: content,
          dirty,
          saving: false,
          conflict: false,
          closePending: dirty && now.closePending,
        });
      }
      // Text typed during the save is not on disk yet, so the editor must not close over it.
      return now === undefined || now.content === content;
    } catch (error: unknown) {
      const now = latest();
      if (now === undefined) return false;
      const conflict = failureReason(error) === 'fileRevisionConflict';
      const { error: _previousError, ...rest } = now;
      publish({
        ...rest,
        saving: false,
        conflict,
        ...(conflict
          ? {}
          : { error: error instanceof Error ? error.message : t('editor', 'saveFailed') }),
      });
      return false;
    }
  };
  const setEncoding = async (label: string) => {
    if (state.status !== 'ready' || state.dirty) return;
    await reload(label);
  };
  const saveAsUtf8 = () => save(false, undefined, true);
  const formatJson = () => {
    if (state.status !== 'ready') return;
    try {
      setContent(`${JSON.stringify(JSON.parse(state.content), null, 2)}\n`);
    } catch {
      publish({ ...state, error: t('editor', 'invalidJson') });
    }
  };
  const togglePreview = () => {
    if (state.status !== 'ready') return;
    const previewVisible = !state.previewVisible;
    publish({
      ...state,
      previewVisible,
      // Large files render their preview only when it is asked for.
      ...(previewVisible && state.large === true
        ? { previewHtml: safeMarkdownHtml(state.content) }
        : {}),
    });
  };
  const toggleLineWrap = () => {
    if (state.status !== 'ready') return;
    const lineWrap = state.lineWrap !== true;
    storeLineWrap(lineWrap);
    publish({ ...state, lineWrap });
  };
  const toggleMapMode = () => {
    if (state.status === 'ready') publish({ ...state, mapMode: state.mapMode !== true });
  };
  const requestClose = () => {
    if (state.status !== 'ready' || !state.dirty) return true;
    publish({ ...state, closePending: true });
    return false;
  };
  const cancelClose = () => {
    if (state.status === 'ready') publish({ ...state, closePending: false });
  };
  void reload();
  return {
    setContent,
    save,
    reload: () => reload(),
    setEncoding,
    saveAsUtf8,
    formatJson,
    togglePreview,
    toggleLineWrap,
    toggleMapMode,
    requestClose,
    cancelClose,
    setCursor: (offset) => {
      cursorOffset = offset;
    },
    linkAtCursor: () =>
      state.status === 'ready' ? detectLinkAt(state.content, cursorOffset) : undefined,
    dispose: () => {
      disposed = true;
      request?.abort();
      if (previewTimer !== undefined) clearTimeout(previewTimer);
    },
  };
}

const LINE_WRAP_KEY = 'fm-editor-line-wrap';

/** The person's last line-wrap choice; Markdown wraps until they choose otherwise. */
function storedLineWrap(language: string): boolean {
  try {
    const stored = localStorage.getItem(LINE_WRAP_KEY);
    return stored === null ? language === 'markdown' : stored === '1';
  } catch {
    return language === 'markdown';
  }
}

function storeLineWrap(on: boolean): void {
  try {
    localStorage.setItem(LINE_WRAP_KEY, on ? '1' : '0');
  } catch {
    // Without storage the choice only lasts for this editor.
  }
}
