/** The find bar shown over a terminal (task 0515). */
import m from 'mithril';
import { t } from '../../i18n';
import type { SearchOutcome, TerminalSearch } from './terminal-search';

function outcomeText(outcome: SearchOutcome): string {
  switch (outcome.kind) {
    case 'idle':
      return '';
    case 'invalidRegex':
      return t('terminal', 'findInvalidRegex');
    case 'none':
      return t('terminal', 'findNoResults');
    case 'found':
      return outcome.current === 0
        ? String(outcome.total)
        : t('terminal', 'findCount', { current: outcome.current, total: outcome.total });
  }
}

/** `close` also returns focus to the terminal. */
export function findBar(search: TerminalSearch, close: () => void): m.Children {
  const { query, caseSensitive, regex, outcome } = search.state;
  const button = (label: string, content: string, onclick: () => void, pressed?: boolean) =>
    m(
      'button.fm-terminal-find-button',
      {
        type: 'button',
        title: label,
        'aria-label': label,
        ...(pressed === undefined ? {} : { 'aria-pressed': String(pressed) }),
        onclick,
      },
      content,
    );
  return m(
    '.fm-terminal-find',
    {
      role: 'search',
      onkeydown: (event: KeyboardEvent) => {
        // The file manager's own shortcuts must not act on keys typed here.
        event.stopPropagation();
        if (event.key === 'Escape') close();
        else if (event.key === 'Enter' && event.target instanceof HTMLInputElement) {
          if (event.shiftKey) search.previous();
          else search.next();
        } else if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'f') {
          (event.currentTarget as HTMLElement).querySelector('input')?.select();
        } else return;
        event.preventDefault();
      },
    },
    [
      m('input.fm-terminal-find-input.browser-default', {
        type: 'text',
        value: query,
        placeholder: t('terminal', 'findPlaceholder'),
        'aria-label': t('terminal', 'findPlaceholder'),
        spellcheck: false,
        autocomplete: 'off',
        oncreate: ({ dom }: m.VnodeDOM) => {
          (dom as HTMLInputElement).focus();
          (dom as HTMLInputElement).select();
        },
        oninput: (event: Event) => search.setQuery((event.target as HTMLInputElement).value),
      }),
      m('span.fm-terminal-find-count', { 'aria-live': 'polite' }, outcomeText(outcome)),
      button(
        t('terminal', 'findCaseSensitive'),
        'Aa',
        () => search.toggle('caseSensitive'),
        caseSensitive,
      ),
      button(t('terminal', 'findRegex'), '.*', () => search.toggle('regex'), regex),
      button(t('terminal', 'findPrevious'), '↑', search.previous),
      button(t('terminal', 'findNext'), '↓', search.next),
      button(t('terminal', 'findClose'), '×', close),
    ],
  );
}
