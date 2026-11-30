/**
 * The menu over a composer's text (the chat pane and the terminal's question box alike): `/` at the
 * start of the text lists commands and skills, `@` anywhere lists files. Choosing an entry replaces
 * what was typed after the trigger.
 */
import m from 'mithril';
import './composer-menu.css';

/** One thing the menu offers. */
export interface MenuEntry {
  readonly kind: 'command' | 'skill' | 'file';
  /** A command or skill name, or a path (folders end with `/`). */
  readonly name: string;
  /** Shown beside the name: a skill's description, or nothing. */
  readonly label: string;
}

/** The trigger the caret is in: what was typed after `/` or `@`, and where the trigger starts. */
export interface MenuTrigger {
  readonly kind: 'slash' | 'mention';
  readonly start: number;
  readonly query: string;
}

/** Most entries the menu lists at once. */
const MAX_ENTRIES = 50;

/** The trigger the caret is in, or `undefined` when neither applies. */
export function triggerAt(text: string, caret: number): MenuTrigger | undefined {
  const before = text.slice(0, caret);
  const slash = /^\/(\S*)$/.exec(before);
  if (slash !== null) return { kind: 'slash', start: 0, query: slash[1] ?? '' };
  const mention = /(?:^|\s)@(\S*)$/.exec(before);
  if (mention === null) return undefined;
  const query = mention[1] ?? '';
  return { kind: 'mention', start: before.length - query.length - 1, query };
}

/** The entries that match the trigger: `/` offers commands and skills, `@` offers files. */
export function matchingEntries(trigger: MenuTrigger, entries: readonly MenuEntry[]): MenuEntry[] {
  const query = trigger.query.toLowerCase();
  const matches = entries.filter((entry) => {
    if (trigger.kind === 'slash') {
      return entry.kind !== 'file' && entry.name.toLowerCase().startsWith(query);
    }
    if (entry.kind !== 'file') return false;
    if (query === '') return true;
    // A path matches by its start, or by the start of its last name (`@main` finds `src/main.ts`).
    const name = entry.name.replace(/\/$/, '').split('/').pop() ?? '';
    return entry.name.toLowerCase().startsWith(query) || name.toLowerCase().startsWith(query);
  });
  return matches.slice(0, MAX_ENTRIES);
}

/** The text with the trigger replaced by the chosen entry, and the caret after it. */
export function applyEntry(
  text: string,
  caret: number,
  trigger: MenuTrigger,
  entry: MenuEntry,
): { readonly text: string; readonly caret: number } {
  const insert =
    trigger.kind === 'slash'
      ? `/${entry.name} `
      : `@${/\s/.test(entry.name) ? `"${entry.name}"` : entry.name}${entry.name.endsWith('/') ? '' : ' '}`;
  const next = text.slice(0, trigger.start) + insert + text.slice(caret);
  return { text: next, caret: trigger.start + insert.length };
}

/** The menu's index after a key: arrows move (wrapping), and the index stays inside the list. */
export function movedIndex(index: number, count: number, step: 1 | -1): number {
  if (count === 0) return 0;
  return (Math.min(index, count - 1) + step + count) % count;
}

/** The menu's list above a composer; a press on an entry chooses it and keeps the focus in the field. */
export function composerMenu(
  entries: readonly MenuEntry[],
  active: number,
  choose: (entry: MenuEntry) => void,
  label: string,
): m.Children {
  if (entries.length === 0) return undefined;
  const current = Math.min(active, entries.length - 1);
  return m(
    'ul.fm-composer-menu',
    { role: 'listbox', 'aria-label': label },
    entries.map((entry, index) =>
      m(
        'li.fm-composer-menu-item',
        {
          role: 'option',
          'aria-selected': String(index === current),
          class: index === current ? 'fm-composer-menu-active' : undefined,
          onmousedown: (event: Event) => {
            event.preventDefault();
            choose(entry);
          },
        },
        [
          m(
            'span.fm-composer-menu-name',
            entry.kind === 'file'
              ? entry.name
              : `${entry.kind === 'skill' || entry.kind === 'command' ? '/' : ''}${entry.name}`,
          ),
          entry.label === '' ? undefined : m('span.fm-composer-menu-label', entry.label),
        ],
      ),
    ),
  );
}

/**
 * Whether the trigger's text already is the entry (`/clear` typed in full): Enter then sends the
 * message as typed, rather than choosing the entry again.
 */
export function typedInFull(trigger: MenuTrigger, entry: MenuEntry): boolean {
  return trigger.query.toLowerCase() === entry.name.toLowerCase();
}
