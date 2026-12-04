import {
  closeSearchPanel,
  findNext,
  findPrevious,
  getSearchQuery,
  openSearchPanel,
  replaceAll,
  replaceNext,
  SearchQuery,
  selectMatches,
  setSearchQuery,
} from '@codemirror/search';
import type { EditorState } from '@codemirror/state';
import type { EditorView, Panel, ViewUpdate } from '@codemirror/view';
import m from 'mithril';
import {
  caretLeftIcon,
  caretRightIcon,
  closeIcon,
  letterCaseIcon,
  listDotsIcon,
  regexIcon,
  replaceAllIcon,
  replaceIcon,
  wholeWordIcon,
} from '../../components/tabler-icons';
import { labelWithBinding, tooltip } from '../../components/tooltip';
import { t } from '../../i18n';

/** Counting stops here: a huge file with a one-letter query must not stall every keystroke. */
const MAX_COUNTED_MATCHES = 5000;
const ICON_SIZE = 14;
const TOGGLE_KEYS: ReadonlySet<string> = new Set(['KeyC', 'KeyW', 'KeyR']);

interface MatchStats {
  readonly total: number;
  /** 1-based number of the match the selection sits on, or 0 when it sits on none. */
  readonly current: number;
  readonly capped: boolean;
}

export function countMatches(state: EditorState, query: SearchQuery): MatchStats {
  if (!query.search || !query.valid) return { total: 0, current: 0, capped: false };
  const selection = state.selection.main;
  const cursor = query.getCursor(state);
  let total = 0;
  let current = 0;
  for (let next = cursor.next(); !next.done; next = cursor.next()) {
    total += 1;
    if (next.value.from === selection.from && next.value.to === selection.to) current = total;
    if (total >= MAX_COUNTED_MATCHES) return { total, current, capped: true };
  }
  return { total, current, capped: false };
}

/** A VS Code style find/replace widget in the editor's top right corner (two rows: find with
 * previous / next / select-all, replace with replace / replace-all; match case, whole word and
 * regular expression as icon toggles). It drives CodeMirror's own search state, so the match
 * highlighting, Mod-G and Escape keep working. */
export class FindPanel implements Panel {
  readonly dom: HTMLElement;
  readonly top = true;
  private searchText: string;
  private replaceText: string;
  private caseSensitive: boolean;
  private regexp: boolean;
  private wholeWord: boolean;

  constructor(private readonly view: EditorView) {
    const query = getSearchQuery(view.state);
    this.searchText = query.search;
    this.replaceText = query.replace;
    this.caseSensitive = query.caseSensitive;
    this.regexp = query.regexp;
    this.wholeWord = query.wholeWord;
    this.dom = document.createElement('div');
    this.dom.className = 'fm-find-panel cm-search';
    this.dom.addEventListener('keydown', (event) => this.onKeyDown(event));
    this.render();
  }

  mount(): void {
    const field = this.dom.querySelector<HTMLInputElement>('input[main-field]');
    field?.focus();
    field?.select();
  }

  update(update: ViewUpdate): void {
    for (const transaction of update.transactions) {
      for (const effect of transaction.effects) {
        if (effect.is(setSearchQuery)) this.adopt(effect.value);
      }
    }
    if (update.docChanged || update.selectionSet || update.transactions.length > 0) this.render();
  }

  /** A query set from elsewhere (for example "find selection") shows up in the fields. */
  private adopt(query: SearchQuery): void {
    this.searchText = query.search;
    this.replaceText = query.replace;
    this.caseSensitive = query.caseSensitive;
    this.regexp = query.regexp;
    this.wholeWord = query.wholeWord;
  }

  private commit(): void {
    this.view.dispatch({
      effects: setSearchQuery.of(
        new SearchQuery({
          search: this.searchText,
          replace: this.replaceText,
          caseSensitive: this.caseSensitive,
          regexp: this.regexp,
          wholeWord: this.wholeWord,
        }),
      ),
    });
  }

  private onKeyDown(event: KeyboardEvent): void {
    const target = event.target;
    if (event.key === 'Escape') {
      event.preventDefault();
      closeSearchPanel(this.view);
      this.view.focus();
    } else if ((event.metaKey || event.ctrlKey) && event.altKey && TOGGLE_KEYS.has(event.code)) {
      // Cmd/Ctrl+Alt+C / W / R, as in VS Code. `code`, not `key`: Option+letter types a symbol.
      event.preventDefault();
      if (event.code === 'KeyC') this.caseSensitive = !this.caseSensitive;
      else if (event.code === 'KeyW') this.wholeWord = !this.wholeWord;
      else this.regexp = !this.regexp;
      this.commit();
    } else if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && event.altKey) {
      event.preventDefault();
      replaceAll(this.view);
    } else if (event.key === 'Enter' && target instanceof HTMLInputElement) {
      event.preventDefault();
      if (target.name === 'replace') replaceNext(this.view);
      else if (event.shiftKey) findPrevious(this.view);
      else findNext(this.view);
    }
  }

  private run(command: (view: EditorView) => boolean): void {
    command(this.view);
  }

  private iconButton(
    label: string,
    icon: m.Children,
    onclick: () => void,
    options: {
      disabled?: boolean;
      pressed?: boolean;
      /** Left out of the Tab order (still clickable, and reachable by shortcut). */
      skipTab?: boolean;
      /** Grid cell, as [row, column]. */
      cell?: readonly [number, number];
      /** The stored-binding form (`CTRL+ALT+C`) of the shortcut that does the same, for the tooltip. */
      binding?: string;
    } = {},
  ): m.Vnode {
    return tooltip(
      labelWithBinding(label, options.binding),
      m(
        'button.fm-find-button',
        {
          type: 'button',
          ...(options.skipTab === true ? { tabindex: -1 } : {}),
          disabled: options.disabled === true,
          'aria-label': label,
          ...(options.pressed === undefined ? {} : { 'aria-pressed': String(options.pressed) }),
          class: options.pressed === true ? 'is-on' : undefined,
          onclick: (event: MouseEvent & { redraw?: boolean }) => {
            event.redraw = false;
            onclick();
          },
        },
        icon,
      ),
      options.cell === undefined
        ? undefined
        : { style: { gridRow: String(options.cell[0]), gridColumn: String(options.cell[1]) } },
    );
  }

  private toggle(
    label: string,
    icon: m.Children,
    value: boolean,
    set: (next: boolean) => void,
    binding: string,
  ): m.Vnode {
    return this.iconButton(
      label,
      icon,
      () => {
        set(!value);
        this.commit();
      },
      { pressed: value, skipTab: true, binding },
    );
  }

  /** `current/total`: 0 while the selection is not on a match. */
  private statusText(stats: MatchStats): string {
    if (!this.searchText) return '';
    return `${stats.current}/${stats.capped ? `${stats.total}+` : stats.total}`;
  }

  private render(): void {
    const query = getSearchQuery(this.view.state);
    const stats = countMatches(this.view.state, query);
    const none = stats.total === 0;
    const readOnly = this.view.state.readOnly;
    const input = (
      name: 'search' | 'replace',
      placeholder: string,
      value: string,
      set: (next: string) => void,
    ) =>
      m('input.cm-textfield.browser-default.fm-find-input', {
        name,
        type: 'text',
        value,
        placeholder,
        'aria-label': placeholder,
        spellcheck: false,
        autocomplete: 'off',
        ...(name === 'search' ? { 'main-field': 'true' } : {}),
        oninput: (event: InputEvent & { redraw?: boolean }) => {
          event.redraw = false;
          set((event.target as HTMLInputElement).value);
          this.commit();
        },
      });

    const replaceInput = readOnly
      ? undefined
      : input('replace', t('findPanel', 'replace'), this.replaceText, (next) => {
          this.replaceText = next;
        });
    // DOM order is the Tab order (search, replace, then the buttons); the grid places each cell.
    m.render(this.dom, [
      m('.fm-find-field', { style: { gridRow: '1', gridColumn: '1' } }, [
        input('search', t('findPanel', 'find'), this.searchText, (next) => {
          this.searchText = next;
        }),
        this.toggle(
          t('findPanel', 'matchCase'),
          letterCaseIcon({ size: ICON_SIZE }),
          this.caseSensitive,
          (next) => {
            this.caseSensitive = next;
          },
          'CTRL+ALT+C',
        ),
        this.toggle(
          t('findPanel', 'wholeWord'),
          wholeWordIcon({ size: ICON_SIZE }),
          this.wholeWord,
          (next) => {
            this.wholeWord = next;
          },
          'CTRL+ALT+W',
        ),
        this.toggle(
          t('findPanel', 'regexp'),
          regexIcon({ size: ICON_SIZE }),
          this.regexp,
          (next) => {
            this.regexp = next;
          },
          'CTRL+ALT+R',
        ),
      ]),
      replaceInput,
      this.iconButton(
        t('findPanel', 'previous'),
        caretLeftIcon({ size: ICON_SIZE }),
        () => this.run(findPrevious),
        { disabled: none, cell: [1, 2], binding: 'SHIFT+ENTER' },
      ),
      this.iconButton(
        t('findPanel', 'next'),
        caretRightIcon({ size: ICON_SIZE }),
        () => this.run(findNext),
        { disabled: none, cell: [1, 3], binding: 'ENTER' },
      ),
      this.iconButton(
        t('findPanel', 'selectAll'),
        listDotsIcon({ size: ICON_SIZE }),
        () => this.run(selectMatches),
        { disabled: none, cell: [1, 4] },
      ),
      this.iconButton(
        t('findPanel', 'close'),
        closeIcon({ size: ICON_SIZE }),
        () => {
          closeSearchPanel(this.view);
          this.view.focus();
        },
        { cell: [1, 5], binding: 'ESCAPE' },
      ),
      readOnly
        ? undefined
        : [
            this.iconButton(
              t('findPanel', 'replaceOne'),
              replaceIcon({ size: ICON_SIZE }),
              () => this.run(replaceNext),
              { disabled: none, cell: [2, 2] },
            ),
            this.iconButton(
              t('findPanel', 'replaceAll'),
              replaceAllIcon({ size: ICON_SIZE }),
              () => this.run(replaceAll),
              { disabled: none, cell: [2, 3], binding: 'CTRL+ALT+ENTER' },
            ),
          ],
      m(
        'span.fm-find-status',
        { 'aria-live': 'polite', class: none && this.searchText ? 'is-empty' : undefined },
        this.statusText(stats),
      ),
    ]);
  }
}

/** Opens the find panel (if needed) and puts the caret in its replace field; a read-only
 * document has none, so the search field gets the focus instead. */
export function openReplace(view: EditorView): boolean {
  openSearchPanel(view);
  const field =
    view.dom.querySelector<HTMLInputElement>('.fm-find-panel input[name=replace]') ??
    view.dom.querySelector<HTMLInputElement>('.fm-find-panel input[name=search]');
  field?.focus();
  field?.select();
  return true;
}
