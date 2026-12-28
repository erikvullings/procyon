import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { syntaxHighlighting } from '@codemirror/language';
import { search, searchKeymap } from '@codemirror/search';
import { Compartment, EditorSelection, EditorState, type Extension } from '@codemirror/state';
import {
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from '@codemirror/view';
import m, { type FactoryComponent } from 'mithril';
import { activeTheme, subscribeActiveTheme } from '../../themes/active-theme';
import { highlightStyleFor } from '../../themes/highlight-style';
import { contentChanges } from './content-changes';
import {
  DEFAULT_EDITOR_PREFERENCES,
  type EditorPreferences,
  editingExtensions,
  indentationExtensions,
} from './editor-extensions';
import {
  type EditableLanguage,
  loadedLanguage,
  loadedLinter,
  loadLanguage,
  loadLinter,
} from './editor-language';
import { editorPhrases } from './editor-phrases';
import { FindPanel, openReplace } from './find-panel';
import type { Indentation } from './indentation';
import { type DetectedLink, detectLinkInLine } from './link-detection';

/** Where an image being saved goes, kept in step with edits made meanwhile. */
interface PendingInsert {
  from: number;
  to: number;
  readonly documentKey: string | undefined;
}

export interface CodeMirrorEditorAttrs {
  /** Saves a pasted or dropped image and returns the Markdown to insert (task 0531). */
  readonly onImage?: (file: File) => Promise<string | undefined>;
  readonly content: string;
  /** Which document `content` is; another key means another document in the same editor. */
  readonly documentKey?: string;
  /** Loaded on first use; the text shows uncoloured until then. */
  readonly language?: EditableLanguage;
  /** Marks problems in the language, where it has a linter. */
  readonly lint?: boolean;
  /** Editing aids, ignored when read-only. */
  readonly preferences?: EditorPreferences;
  readonly indentation?: Indentation;
  readonly readOnly?: boolean;
  /** Wraps long lines instead of scrolling sideways. */
  readonly lineWrapping?: boolean;
  readonly extensions?: readonly Extension[];
  readonly onChange?: (content: string) => void;
  readonly onSave?: () => void;
  readonly selection?: { readonly from: number; readonly to: number };
  /**
   * Whether CodeMirror's own find/replace panel (Mod-F, F3/Shift-F3) is active. Defaults to
   * `true`, appropriate for the F4 editor, which always has the whole file loaded. The F3
   * viewer sets this to `false`: it lazily loads large files in windows (see
   * `TEXT_WINDOW_BYTES` in `file-viewer-controller.ts`), so CodeMirror's built-in search - which
   * only searches the in-memory `EditorState.doc`, i.e. whatever's been scrolled into view so
   * far - would silently shadow the viewer's own toolbar search, which is backed by a
   * whole-file `search_in_file` backend scan.
   */
  readonly enableBuiltInSearch?: boolean;
  /** Called for Mod-F when `enableBuiltInSearch` is `false`, so the caller can redirect the
   * shortcut to its own whole-file-aware search UI instead of leaving it a dead keystroke. */
  readonly onFindShortcut?: () => void;
  /** Called for a right-click on a path or URL, which suppresses the browser's own menu (task 0271). */
  readonly onLinkContextMenu?: (hit: {
    readonly link: DetectedLink;
    readonly x: number;
    readonly y: number;
  }) => void;
  /** Reports the caret position whenever the selection moves (task 0271). */
  readonly onCursorChange?: (offset: number) => void;
}

/**
 * Scrolls `pos` into view within the nearest scrollable ancestor of `view.dom` (walking up from
 * its *parent*, so `.cm-scroller` itself - a descendant, never an ancestor, of `view.dom` - is
 * never matched). `EditorView.scrollIntoView` alone only moves `.cm-scroller`'s own scroll
 * position, which does nothing when a *host* page instead relies on an ancestor wrapper (like the
 * F3 viewer's `.fm-file-viewer-body-text`, whose CSS leaves `.cm-editor` unconstrained-height so
 * the wrapper does the scrolling) - this covers that case too, while safely no-oping for hosts
 * (like the F4 editor) where `.cm-scroller` already is the real scrolling element and no ancestor
 * has real overflow to begin with.
 *
 * `coordsAtPos` triggers CodeMirror's synchronous layout-measurement pass, which throws in test
 * environments (jsdom) that don't implement `Range.getClientRects` - real browsers (and Tauri's
 * WKWebView) always support it, so this is purely a test-environment guard, not a feature check
 * that's expected to ever fail outside tests.
 */
function scrollPositionIntoView(view: EditorView, pos: number): void {
  let coords: ReturnType<EditorView['coordsAtPos']>;
  try {
    coords = view.coordsAtPos(pos);
  } catch {
    return;
  }
  if (coords === null) return;
  for (
    let ancestor = view.dom.parentElement;
    ancestor !== null;
    ancestor = ancestor.parentElement
  ) {
    if (ancestor.scrollHeight <= ancestor.clientHeight) continue;
    if (!/(auto|scroll)/.test(getComputedStyle(ancestor).overflowY)) continue;
    const rect = ancestor.getBoundingClientRect();
    const target = coords.top - rect.top + ancestor.scrollTop - ancestor.clientHeight / 2;
    ancestor.scrollTo({ top: Math.max(0, target) });
    return;
  }
}

// Built once: every new theme adds its rules to the document for good.
const editorTheme = EditorView.theme({
  '&': {
    backgroundColor: 'var(--fm-surface)',
    color: 'var(--fm-text)',
    // Same face and size as the viewer's JSON/hex blocks. `.cm-scroller` sets its own generic
    // `monospace`, which would otherwise win over the `&` rule.
    fontFamily: 'var(--fm-font-mono)',
    fontSize: 'var(--fm-font-size)',
  },
  // CodeMirror's base theme draws a dotted focus outline that overpaints the header's border
  // above it; the caret and the pane cursor already show where focus is.
  '&.cm-focused': { outline: 'none' },
  '.cm-scroller': { fontFamily: 'var(--fm-font-mono)' },
  '.cm-content': { caretColor: 'var(--fm-accent)' },
  '.cm-cursor, .cm-dropCursor': { borderLeftColor: 'var(--fm-accent)' },
  '&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection':
    {
      backgroundColor: 'var(--fm-editor-selection)',
      color: 'var(--fm-text)',
    },
  '.cm-gutters': {
    backgroundColor: 'var(--fm-surface)',
    color: 'var(--fm-text-muted)',
    borderRightColor: 'var(--fm-border)',
  },
  '.cm-activeLine, .cm-activeLineGutter': { backgroundColor: 'var(--fm-hover)' },
  '.cm-activeLineGutter': { color: 'var(--fm-text)' },
  '.cm-tooltip': {
    backgroundColor: 'var(--fm-surface-elevated)',
    color: 'var(--fm-text)',
    border: '1px solid var(--fm-border)',
  },
  '.cm-tooltip-autocomplete > ul > li[aria-selected]': {
    backgroundColor: 'var(--fm-accent)',
    color: 'var(--fm-on-accent)',
  },
  '.cm-foldPlaceholder': {
    backgroundColor: 'var(--fm-hover)',
    color: 'var(--fm-text-muted)',
    borderColor: 'var(--fm-border)',
  },
  '.cm-selectionMatch': { backgroundColor: 'var(--fm-hover)' },
  // The go-to-line dialog; the app's form styling would make its input several lines high.
  '.cm-dialog input.cm-textfield': {
    height: 'auto',
    width: 'auto',
    margin: '0 4px',
    padding: '2px 4px',
    color: 'var(--fm-text)',
    backgroundColor: 'var(--fm-surface)',
    border: '1px solid var(--fm-border)',
  },
  '.cm-dialog button.cm-button': {
    padding: '2px 10px',
    color: 'var(--fm-on-accent)',
    backgroundColor: 'var(--fm-accent)',
    backgroundImage: 'none',
    border: 'none',
  },
  '.cm-dialog-close': { color: 'var(--fm-text)' },
  '.cm-panels': {
    backgroundColor: 'var(--fm-surface-elevated)',
    color: 'var(--fm-text)',
  },
  // The find widget floats over the top right corner, like VS Code's.
  '.cm-panels.cm-panels-top': {
    position: 'absolute',
    top: '0',
    right: '14px',
    left: 'auto',
    height: '0',
    overflow: 'visible',
    backgroundColor: 'transparent',
    border: 'none',
  },
  // Grid: [field | prev | next | all | close] over [replace | replace one | replace all | count].
  '.fm-find-panel': {
    display: 'grid',
    gridTemplateColumns: '210px 20px 20px 24px 24px',
    gridAutoRows: 'min-content',
    alignItems: 'center',
    rowGap: '2px',
    width: 'max-content',
    maxWidth: 'calc(100vw - 40px)',
    padding: '4px 6px',
    fontFamily: 'var(--fm-font-family)',
    fontSize: 'var(--fm-font-size)',
    backgroundColor: 'var(--fm-surface-elevated)',
    color: 'var(--fm-text)',
    border: '1px solid var(--fm-border)',
    borderTop: 'none',
    borderRadius: '0 0 6px 6px',
    boxShadow: 'var(--fm-shadow)',
  },
  '.fm-find-field': {
    display: 'flex',
    alignItems: 'center',
    gap: '0',
    minWidth: '0',
    marginRight: '6px',
    borderBottom: '1px solid var(--fm-border)',
  },
  '.fm-find-field:focus-within, .fm-find-panel > .fm-find-input:focus': {
    borderBottomColor: 'var(--fm-accent)',
  },
  '.fm-find-panel .fm-find-input': {
    flex: '1 1 auto',
    width: '100%',
    minWidth: '0',
    height: 'auto',
    margin: '0',
    padding: '2px 2px',
    font: 'inherit',
    color: 'var(--fm-text)',
    backgroundColor: 'transparent',
    border: 'none',
    borderRadius: '0',
    boxShadow: 'none',
    outline: 'none',
  },
  '.fm-find-panel > .fm-find-input': {
    gridColumn: '1',
    width: 'auto',
    marginRight: '6px',
    borderBottom: '1px solid var(--fm-border)',
  },
  '.fm-find-input::placeholder': { color: 'var(--fm-text-muted)' },
  '.fm-find-button': {
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    width: '20px',
    height: '20px',
    padding: '0',
    color: 'var(--fm-icon)',
    backgroundColor: 'transparent',
    backgroundImage: 'none',
    border: 'none',
    borderRadius: '3px',
    cursor: 'pointer',
  },
  '.fm-find-field .fm-find-button': { width: '18px', height: '18px' },
  '.fm-find-button:hover:not(:disabled), .fm-find-button:focus-visible': {
    color: 'var(--fm-icon-hover)',
    backgroundColor: 'var(--fm-hover)',
  },
  '.fm-find-button:disabled': { opacity: '0.35', cursor: 'default' },
  '.fm-find-button.is-on': {
    color: 'var(--fm-on-accent)',
    backgroundColor: 'var(--fm-accent)',
  },
  '.fm-find-status': {
    gridColumn: '4 / 6',
    justifySelf: 'stretch',
    textAlign: 'center',
    whiteSpace: 'nowrap',
    fontSize: '11px',
    color: 'var(--fm-text-muted)',
  },
  '.fm-find-status.is-empty': { color: 'var(--fm-error)' },
  // The same tokens the viewer's search highlights use, each paired with its readable text.
  // Syntax-highlight spans carry their own colour: force the readable one on every part of a
  // match, or a yellowish string token vanishes against the yellow highlight.
  '.cm-searchMatch, .cm-searchMatch span': {
    color: 'var(--fm-search-highlight-text) !important',
  },
  '.cm-searchMatch': {
    backgroundColor: 'var(--fm-search-highlight)',
    outline: 'none',
  },
  '.cm-searchMatch .cm-selectionMatch': { backgroundColor: 'transparent' },
  '.cm-searchMatch.cm-searchMatch-selected': {
    backgroundColor: 'var(--fm-search-highlight-active)',
  },
});

export const CodeMirrorEditor: FactoryComponent<CodeMirrorEditorAttrs> = () => {
  let view: EditorView | undefined;
  let currentContent = '';
  let currentSelection: { readonly from: number; readonly to: number } | undefined;
  let latestAttrs: CodeMirrorEditorAttrs | undefined;
  const pendingInserts = new Set<PendingInsert>();
  /** Saves each image of `data` and inserts the Markdown for it in place of `from`..`to`. */
  function insertImages(
    editor: EditorView,
    event: Event,
    data: DataTransfer | null,
    save: (file: File) => Promise<string | undefined>,
    from: number,
    to: number,
  ): boolean {
    const images = [...(data?.files ?? [])].filter((file) => file.type.startsWith('image/'));
    if (images.length === 0) return false;
    event.preventDefault();
    const pending: PendingInsert = { from, to, documentKey: latestAttrs?.documentKey };
    pendingInserts.add(pending);
    void (async () => {
      const links: string[] = [];
      for (const image of images) {
        const link = await save(image);
        if (link !== undefined) links.push(link);
      }
      pendingInserts.delete(pending);
      if (links.length === 0 || !editor.dom.isConnected) return;
      // Never into another document than the one it was pasted into.
      if (pending.documentKey !== latestAttrs?.documentKey) return;
      const insert = links.join('\n');
      const cursor = editor.state.selection.main.head;
      editor.dispatch({
        changes: { from: pending.from, to: pending.to, insert },
        // The cursor follows the image only while it is still where the image was pasted.
        ...(cursor >= pending.from && cursor <= pending.to
          ? { selection: { anchor: pending.from + insert.length } }
          : {}),
      });
    })();
    return true;
  }
  let unsubscribeTheme: (() => void) | undefined;
  // Reconfiguring the compartment, not the whole state: a full reconfiguration drops what commands
  // added themselves, so the go-to-line dialog would close on the next redraw.
  const configuration = new Compartment();
  const extensions = (attrs: CodeMirrorEditorAttrs): Extension[] => [
    editorTheme,
    editorPhrases(),
    lineNumbers(),
    // Paints the selection as a decoration independent of native browser selection/focus state.
    // Without this, CodeMirror only syncs its selection into the real DOM `Selection` object
    // while the editor itself has focus (see `DocView.updateSelection` upstream) - so
    // programmatically selecting a search match (see `selection` below) rendered nothing at all
    // while the user was typing in the toolbar search input rather than the editor.
    drawSelection(),
    syntaxHighlighting(highlightStyleFor(activeTheme()), { fallback: true }),
    ...(attrs.enableBuiltInSearch === false
      ? []
      : [
          search({ createPanel: (view) => new FindPanel(view) }),
          // Replace: Cmd+H is the system's "Hide" on macOS, so Cmd+Option+F (as in VS Code,
          // Xcode and BBEdit) opens it there; Ctrl+H elsewhere.
          keymap.of([
            { key: 'Mod-Alt-f', run: openReplace },
            { win: 'Ctrl-h', linux: 'Ctrl-h', run: openReplace },
          ]),
          keymap.of(searchKeymap),
        ]),
    ...(attrs.lineWrapping === true ? [EditorView.lineWrapping] : []),
    EditorState.readOnly.of(attrs.readOnly === true),
    // Always DOM-editable (contenteditable), even in read-only mode: `readOnly` above already
    // blocks every edit transaction, so this only controls whether the content is selectable.
    // Setting `editable: false` for the F3 viewer used to make `.cm-content` non-contenteditable,
    // which silently defeated the app's `user-select: text` override and made the viewed text
    // impossible to select/copy with the mouse.
    EditorView.editable.of(true),
    ...(attrs.readOnly === true
      ? []
      : [
          history(),
          highlightActiveLine(),
          highlightActiveLineGutter(),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          editingExtensions(attrs.preferences ?? DEFAULT_EDITOR_PREFERENCES),
        ]),
    ...(attrs.indentation === undefined ? [] : indentationExtensions(attrs.indentation)),
    ...(attrs.language === undefined ? [] : [loadedLanguage(attrs.language) ?? []]),
    ...(attrs.lint === true && attrs.language !== undefined
      ? [loadedLinter(attrs.language) ?? []]
      : []),
    ...(attrs.extensions ?? []),
    EditorView.domEventHandlers({
      paste: (event, editor) => {
        // Text wins: a copied web page carries both, and the person meant the words.
        const data = event.clipboardData;
        if (attrs.onImage === undefined || data?.getData('text/plain')) return false;
        const { from, to } = editor.state.selection.main;
        return insertImages(editor, event, data, attrs.onImage, from, to);
      },
      drop: (event, editor) => {
        if (attrs.onImage === undefined) return false;
        let position: number | null = null;
        try {
          position = editor.posAtCoords({ x: event.clientX, y: event.clientY });
        } catch {
          // Layout measurement is unavailable (for example in test environments).
        }
        const at = position ?? editor.state.selection.main.from;
        return insertImages(editor, event, event.dataTransfer, attrs.onImage, at, at);
      },
      contextmenu: (event, editor) => {
        if (attrs.onLinkContextMenu === undefined) return false;
        let position: number | null;
        try {
          position = editor.posAtCoords({ x: event.clientX, y: event.clientY });
        } catch {
          // Layout measurement is unavailable (for example in test environments).
          return false;
        }
        if (position === null) return false;
        const line = editor.state.doc.lineAt(position);
        const hit = detectLinkInLine(line.text, position - line.from);
        if (hit === undefined) return false;
        event.preventDefault();
        attrs.onLinkContextMenu({ link: hit, x: event.clientX, y: event.clientY });
        return true;
      },
      keydown: (event) => {
        const isMod = event.metaKey || event.ctrlKey;
        if (isMod && event.key.toLowerCase() === 'f' && attrs.enableBuiltInSearch === false) {
          event.preventDefault();
          event.stopPropagation();
          attrs.onFindShortcut?.();
          return true;
        }
        if (isMod && event.key.toLowerCase() === 's' && attrs.onSave !== undefined) {
          event.preventDefault();
          event.stopPropagation();
          attrs.onSave();
          return true;
        }
        // Keeps these chords from bubbling to the app-wide keymap, which would otherwise
        // intercept them (save/undo/redo, and Mod-F for the in-editor find panel).
        if (isMod && ['a', 'c', 'd', 's', 'z', 'y', 'f', 'g'].includes(event.key.toLowerCase()))
          event.stopPropagation();
        return false;
      },
    }),
    EditorView.updateListener.of((update) => {
      if (update.selectionSet || update.docChanged) {
        attrs.onCursorChange?.(update.state.selection.main.head);
      }
      if (!update.docChanged) return;
      for (const pending of pendingInserts) {
        // Text typed where the image was pasted stays after it.
        const from = update.changes.mapPos(pending.from, -1);
        pending.to =
          pending.from === pending.to
            ? from
            : Math.max(from, update.changes.mapPos(pending.to, -1));
        pending.from = from;
      }
      currentContent = update.state.doc.toString();
      attrs.onChange?.(currentContent);
    }),
  ];
  // Applies `selection` to an already-constructed `view` if it's new (or changed) since the last
  // call - shared by `oncreate` and `onbeforeupdate` so a search-match highlight/scroll applies
  // the very first time a `CodeMirrorEditor` mounts already carrying one, not just on later
  // updates. That first-mount-with-a-selection case is real, not hypothetical: the F3 viewer
  // swaps a markdown file from rendered HTML to this component the moment a match is highlighted
  // (see `renderTextBody`), which Mithril treats as a fresh mount (`oncreate`), not an update of
  // an existing instance (`onbeforeupdate`) - so without this, the first markdown match would
  // never actually highlight or scroll into view.
  function applySelection(selection: CodeMirrorEditorAttrs['selection']): void {
    if (view === undefined || selection === undefined || selection.to > view.state.doc.length) {
      return;
    }
    // Only re-dispatch when the selection actually changed: `onbeforeupdate` runs on every
    // Mithril redraw of this component (e.g. an unrelated search-bar keystroke), and
    // unconditionally re-dispatching would re-center on the same match every time, fighting any
    // scrolling the user just did manually (Arrow/Page keys - see the F3 viewer's keybindings)
    // even though the highlighted match hadn't moved.
    if (
      currentSelection !== undefined &&
      currentSelection.from === selection.from &&
      currentSelection.to === selection.to
    ) {
      return;
    }
    currentSelection = selection;
    view.dispatch({
      selection: EditorSelection.range(selection.from, selection.to),
      effects: EditorView.scrollIntoView(selection.from, { y: 'center' }),
    });
    scrollPositionIntoView(view, selection.from);
  }
  function reconfigure(): void {
    if (view === undefined || latestAttrs === undefined) return;
    view.dispatch({ effects: configuration.reconfigure(extensions(latestAttrs)) });
    view.requestMeasure();
  }
  /** Fetches the parser and linter `attrs` asks for, and applies them when they arrive. */
  function loadParsers(attrs: CodeMirrorEditorAttrs): void {
    const { language } = attrs;
    if (language === undefined) return;
    // A chunk that cannot be fetched leaves plain text; the next redraw tries again.
    const ignore = () => {};
    if (loadedLanguage(language) === undefined) {
      void loadLanguage(language).then(reconfigure, ignore);
    }
    if (attrs.lint === true && loadedLinter(language) === undefined) {
      void loadLinter(language).then(reconfigure, ignore);
    }
  }
  return {
    view: () => m('.fm-code-mirror'),
    oncreate: ({ dom, attrs }) => {
      currentContent = attrs.content;
      view = new EditorView({
        state: EditorState.create({
          doc: attrs.content,
          extensions: configuration.of(extensions(attrs)),
        }),
        parent: dom as HTMLElement,
      });
      applySelection(attrs.selection);
      latestAttrs = attrs;
      loadParsers(attrs);
      // A theme or font change does not always redraw this component.
      unsubscribeTheme = subscribeActiveTheme(reconfigure);
    },
    onbeforeupdate: ({ attrs }) => {
      if (view === undefined) return false;
      latestAttrs = attrs;
      view.dispatch({ effects: configuration.reconfigure(extensions(attrs)) });
      loadParsers(attrs);
      if (attrs.content !== currentContent) {
        const changes = [...contentChanges(currentContent, attrs.content)];
        currentContent = attrs.content;
        view.dispatch({ changes });
      }
      if (attrs.selection === undefined) {
        currentSelection = undefined;
      } else {
        applySelection(attrs.selection);
      }
      return false;
    },
    onremove: () => {
      unsubscribeTheme?.();
      view?.destroy();
      view = undefined;
    },
  };
};
