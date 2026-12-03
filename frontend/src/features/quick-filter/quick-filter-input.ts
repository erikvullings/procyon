import m, { type FactoryComponent, type VnodeDOM } from 'mithril';
import { technicalTextInputAttrs } from '../../a11y/technical-text-input';
import {
  adjustmentsHorizontalIcon,
  closeIcon,
  directoryTreeIcon,
  filterIcon,
  searchIcon,
  sparklesIcon,
} from '../../components/tabler-icons';
import { tooltip } from '../../components/tooltip';
import { t } from '../../i18n';
import { FILE_CLIPBOARD_PASSTHROUGH_ATTRIBUTE, type QuickFilterMatchMode } from './quick-filter';
import './quick-filter.css';

/** Inputs for the inline quick-filter text box. */
export interface QuickFilterInputAttrs {
  readonly query: string;
  readonly onQueryChange: (query: string) => void;
  readonly onCommit: () => void;
  /** Removes the filter and closes the box (Esc and the clear button). */
  readonly onClose: () => void;
  /** Advanced-filter toggle (task 0169); absent where the host offers no advanced mode. */
  readonly advanced?: {
    readonly open: boolean;
    /** How many structured criteria are set. */
    readonly activeCount: number;
    readonly onToggle: () => void;
  };
  /** Recursive "this folder + subfolders" scope toggle (task 0310); absent where unavailable. */
  readonly scope?: {
    readonly recursive: boolean;
    readonly onToggle: () => void;
  };
  /** App-wide fuzzy/contains match mode (task 0314); absent where the host offers no such mode. */
  readonly matchMode?: QuickFilterMatchMode;
  /** Task 0314: flips the global match mode. */
  readonly onToggleMatchMode?: () => void;
}

function hasTextSelection(input: HTMLInputElement): boolean {
  return input.selectionStart !== null && input.selectionStart !== input.selectionEnd;
}

/** Cmd/Ctrl+C or Cmd/Ctrl+X with nothing selected in the input: a file-clipboard command. */
function isFileClipboardShortcut(event: KeyboardEvent): boolean {
  const key = event.key.toLowerCase();
  return (
    (event.metaKey || event.ctrlKey) &&
    !event.altKey &&
    !event.shiftKey &&
    (key === 'c' || key === 'x') &&
    event.currentTarget instanceof HTMLInputElement &&
    !hasTextSelection(event.currentTarget)
  );
}

/** Presentation-only inline filter box; focuses itself once when mounted. */
export const QuickFilterInput: FactoryComponent<QuickFilterInputAttrs> = () => {
  // Closing moves focus to the file list; the resulting blur must not commit the removed filter.
  let closing = false;
  const close = (attrs: QuickFilterInputAttrs) => {
    closing = true;
    attrs.onClose();
  };
  return {
    view: ({ attrs }) =>
      m('.fm-quick-filter', [
        filterIcon({ className: 'fm-quick-filter-icon', size: 14 }),
        m('input.fm-quick-filter-input', {
          ...technicalTextInputAttrs,
          type: 'text',
          value: attrs.query,
          placeholder: t('quickFilter', 'placeholder'),
          'aria-label': t('action', 'quickFilter'),
          [FILE_CLIPBOARD_PASSTHROUGH_ATTRIBUTE]: '',
          oncreate: (vnode: VnodeDOM) => (vnode.dom as HTMLInputElement).focus(),
          oninput: (event: InputEvent) =>
            attrs.onQueryChange((event.currentTarget as HTMLInputElement).value),
          onblur: (event: FocusEvent) => {
            // Moving to the clear button is about to remove the filter; committing first would
            // race the clear against a stale workspace revision.
            if (closing) return;
            const next = event.relatedTarget;
            if (next instanceof HTMLElement && next.classList.contains('fm-quick-filter-clear'))
              return;
            attrs.onCommit();
          },
          onkeydown: (event: KeyboardEvent) => {
            // Let the global handler copy/cut the selected files; everything else is text editing.
            if (isFileClipboardShortcut(event)) return;
            event.stopPropagation();
            if (event.key === 'Escape') {
              event.preventDefault();
              close(attrs);
            } else if (event.key === 'Enter') {
              event.preventDefault();
              attrs.onCommit();
            }
          },
        }),
        // First after the input, so the way out is the first control seen once text is typed.
        tooltip(
          t('quickFilter', 'clear'),
          m(
            'button.fm-quick-filter-clear',
            {
              type: 'button',
              'aria-label': t('quickFilter', 'clear'),
              // Keep focus in the input on pointer press so its blur doesn't commit before clearing.
              onmousedown: (event: MouseEvent) => event.preventDefault(),
              onclick: () => close(attrs),
              onkeydown: (event: KeyboardEvent) => {
                event.stopPropagation();
                if (event.key === 'Escape') {
                  event.preventDefault();
                  close(attrs);
                }
              },
            },
            closeIcon({ size: 14 }),
          ),
        ),
        attrs.advanced === undefined
          ? undefined
          : tooltip(
              t('advancedFilter', 'toggle'),
              m(
                'button.fm-quick-filter-advanced',
                {
                  type: 'button',
                  'aria-label': t('advancedFilter', 'toggle'),
                  'aria-pressed': String(attrs.advanced.open),
                  // Keep the text input's blur from committing before the panel opens.
                  onmousedown: (event: MouseEvent) => event.preventDefault(),
                  onclick: () => attrs.advanced?.onToggle(),
                  onkeydown: (event: KeyboardEvent) => {
                    event.stopPropagation();
                    if (event.key === 'Escape') {
                      event.preventDefault();
                      close(attrs);
                    }
                  },
                },
                [
                  adjustmentsHorizontalIcon({ size: 14 }),
                  attrs.advanced.activeCount > 0
                    ? m('span.fm-quick-filter-advanced-count', String(attrs.advanced.activeCount))
                    : undefined,
                ],
              ),
            ),
        attrs.scope === undefined
          ? undefined
          : tooltip(
              attrs.scope.recursive ? t('quickFilter', 'scopeOn') : t('quickFilter', 'scopeOff'),
              m(
                'button.fm-quick-filter-scope',
                {
                  type: 'button',
                  'aria-label': attrs.scope.recursive
                    ? t('quickFilter', 'scopeOn')
                    : t('quickFilter', 'scopeOff'),
                  'aria-pressed': String(attrs.scope.recursive),
                  // Keep the text input's blur from committing before the toggle flips.
                  onmousedown: (event: MouseEvent) => event.preventDefault(),
                  onclick: () => attrs.scope?.onToggle(),
                },
                directoryTreeIcon({ size: 14 }),
              ),
            ),
        attrs.matchMode === undefined || attrs.onToggleMatchMode === undefined
          ? undefined
          : tooltip(
              t('quickFilter', attrs.matchMode === 'fuzzy' ? 'modeFuzzy' : 'modeContains'),
              m(
                'button.fm-quick-filter-match-mode',
                {
                  type: 'button',
                  'aria-label': t(
                    'quickFilter',
                    attrs.matchMode === 'fuzzy' ? 'modeFuzzy' : 'modeContains',
                  ),
                  'aria-pressed': String(attrs.matchMode === 'fuzzy'),
                  // Keep the text input's blur from committing before the toggle flips.
                  onmousedown: (event: MouseEvent) => event.preventDefault(),
                  onclick: () => attrs.onToggleMatchMode?.(),
                },
                attrs.matchMode === 'fuzzy' ? sparklesIcon({ size: 14 }) : searchIcon({ size: 14 }),
              ),
            ),
      ]),
  };
};
