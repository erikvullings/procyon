import m, { type Children } from 'mithril';
import './toolbar-layout-editor.css';
import type { ToolbarLayoutClient } from '../../api/client/toolbar-layout-client';
import { actionIcon } from '../../components/action-icons';
import { favouriteStarFilledIcon } from '../../components/tabler-icons';
import { t } from '../../i18n';
import type { ActionDescriptor, FavouriteLocation } from '../../models';
import {
  buildToolbarLayout,
  DEFAULT_TOOLBAR_LAYOUT,
  insertSidebarEntry,
  moveSidebarEntry,
  removeSidebarEntry,
  type SidebarEntry,
  shownToolbarLists,
  sidebarEntryKey,
  type ToolbarActionItem,
  type ToolbarLabelMode,
  type ToolbarLayout,
  type ToolbarLayoutItem,
  type ToolbarLists,
} from '../../models/toolbar-layout';

/**
 * A staged toolbar edit. `reset` means the shipped default applies again; otherwise `layout` is the
 * whole saved layout the settings Save button should write.
 */
export interface ToolbarLayoutDraft {
  readonly layout: ToolbarLayout;
  readonly reset: boolean;
}

export interface ToolbarLayoutEditorAttrs {
  readonly client: ToolbarLayoutClient;
  /** Registered actions, which any toolbar or sidebar entry may name. */
  readonly actions: readonly ActionDescriptor[];
  /** Saved favourite locations, which the sidebar may list. */
  readonly favourites: readonly FavouriteLocation[];
  /** Whether the compact toolbar is on; it decides the bar while no layout is saved. */
  readonly compact: boolean;
  /** Actions the bar shows inline at the last measured width; undefined until measured. */
  readonly visibleCount: number | undefined;
  /** Told after each edit. Nothing is saved until the settings Save button persists the draft. */
  readonly onDraftChange: (draft: ToolbarLayoutDraft) => void;
}

/** Display names of the built-in toolbar controls, which the shell renders itself. */
const BUILT_IN_LABELS: Readonly<Record<string, () => string>> = {
  'client.back': () => t('shell', 'back'),
  'client.forward': () => t('shell', 'forward'),
  'core.parent': () => t('shell', 'parentDirectory'),
  'core.findFiles': () => t('shell', 'findFiles'),
  'client.searchKnowledge': () => t('knowledgeSearch', 'openTitle'),
  'client.exploreThemes': () => t('themes', 'openTitle'),
  'client.clusterPhotos': () => t('photoCluster', 'openTitle'),
  'client.basketAdd': () => t('basket', 'add'),
  'client.basketToggle': () => t('basket', 'open'),
  'core.compareDirectories': () => t('shell', 'comparePanes'),
  'client.syncBrowsing': () => t('pane', 'syncBrowsingOff'),
  'core.palette': () => t('shell', 'commandPalette'),
};

const BUILT_IN_IDS = Object.keys(BUILT_IN_LABELS);

/** The name shown for an action id, falling back to the id for one that is no longer registered. */
export function toolbarActionLabel(actionId: string, actions: readonly ActionDescriptor[]): string {
  const registered = actions.find((action) => action.id === actionId);
  if (registered !== undefined) return registered.title;
  const builtIn = BUILT_IN_LABELS[actionId];
  return builtIn === undefined ? actionId : builtIn();
}

/** Every id the person can place: built-in controls first, then the registered actions. */
export function placeableActionIds(actions: readonly ActionDescriptor[]): string[] {
  const ids = new Set<string>(BUILT_IN_IDS);
  for (const action of actions) ids.add(action.id);
  return [...ids];
}

/** Where the person is in one list: the selected row, and the last row they selected. */
interface ListState {
  readonly selected?: number | undefined;
  /** The insertion anchor: new entries go below it, so it survives moving the selection away. */
  readonly last?: number | undefined;
}

interface Option {
  readonly value: string;
  readonly name: string;
  readonly icon: Children;
}

interface Entry {
  readonly name: string;
  readonly icon: Children;
}

const SEPARATOR_VALUE = 'separator';
const ACTION_PREFIX = 'action:';
const FAVOURITE_PREFIX = 'favourite:';

const separatorGlyph = (): Children => m('span.toolbar-transfer-separator');

const barEntry = (attrs: ToolbarLayoutEditorAttrs, item: ToolbarLayoutItem): Entry => {
  if (item.kind === 'separator') {
    return { name: t('settings', 'toolbarEditorSeparator'), icon: separatorGlyph() };
  }
  if (item.kind === 'overflow') return { name: '', icon: undefined };
  return {
    name: toolbarActionLabel(item.actionId, attrs.actions),
    icon: actionIcon(item.actionId),
  };
};

const moreEntry = (attrs: ToolbarLayoutEditorAttrs, item: ToolbarActionItem): Entry => ({
  name: toolbarActionLabel(item.actionId, attrs.actions),
  icon: actionIcon(item.actionId),
});

/** One list with its own up and down arrows under it. */
const listColumn = (spec: {
  readonly title: string;
  readonly entries: readonly Entry[];
  readonly state: ListState;
  readonly empty: string;
  readonly onSelect: (index: number) => void;
  readonly onMove: (delta: -1 | 1) => void;
  readonly footer?: Children;
}): Children => {
  const index = spec.state.selected;
  const last = spec.entries.length - 1;
  return m('.toolbar-transfer-column', [
    m('h5', spec.title),
    m(
      '.toolbar-transfer-list',
      spec.entries.length === 0
        ? m('p.toolbar-editor-empty', spec.empty)
        : spec.entries.map((entry, i) =>
            m(
              'button.toolbar-transfer-item',
              {
                type: 'button',
                'aria-pressed': String(index === i),
                onclick: () => spec.onSelect(i),
              },
              [m('span.toolbar-transfer-icon', entry.icon), m('span', entry.name)],
            ),
          ),
    ),
    m('.toolbar-transfer-order', [
      m(
        'button.btn-small.toolbar-transfer-up',
        {
          type: 'button',
          title: t('settings', 'toolbarEditorMoveUp'),
          'aria-label': t('settings', 'toolbarEditorMoveUp'),
          disabled: index === undefined || index === 0,
          onclick: () => spec.onMove(-1),
        },
        '▲',
      ),
      m(
        'button.btn-small.toolbar-transfer-down',
        {
          type: 'button',
          title: t('settings', 'toolbarEditorMoveDown'),
          'aria-label': t('settings', 'toolbarEditorMoveDown'),
          disabled: index === undefined || index >= last,
          onclick: () => spec.onMove(1),
        },
        '▼',
      ),
    ]),
    spec.footer,
  ]);
};

/** The options that can still be placed, with the chosen one highlighted. */
const availableColumn = (
  title: string,
  options: readonly Option[],
  selected: string | undefined,
  onSelect: (value: string) => void,
): Children =>
  m('.toolbar-transfer-column', [
    m('h5', title),
    m(
      '.toolbar-transfer-list',
      options.map((option) =>
        m(
          'button.toolbar-transfer-item',
          {
            type: 'button',
            'aria-pressed': String(selected === option.value),
            onclick: () => onSelect(option.value),
          },
          [m('span.toolbar-transfer-icon', option.icon), m('span', option.name)],
        ),
      ),
    ),
  ]);

/** The arrows between the columns: add the selected option, remove the selected entry. */
const transferButtons = (spec: {
  readonly canAdd: boolean;
  readonly canRemove: boolean;
  readonly onAdd: () => void;
  readonly onRemove: () => void;
  readonly extra?: Children;
}): Children => {
  const addLabel = t('settings', 'toolbarEditorAddEntry');
  const removeLabel = t('settings', 'toolbarEditorRemoveEntry');
  return m('.toolbar-transfer-actions', [
    m(
      'button.btn-small.toolbar-transfer-add',
      {
        type: 'button',
        title: addLabel,
        'aria-label': addLabel,
        disabled: !spec.canAdd,
        onclick: spec.onAdd,
      },
      '◀',
    ),
    m(
      'button.btn-small.toolbar-transfer-remove',
      {
        type: 'button',
        title: removeLabel,
        'aria-label': removeLabel,
        disabled: !spec.canRemove,
        onclick: spec.onRemove,
      },
      '▶',
    ),
    spec.extra,
  ]);
};

const transfer = (left: Children, middle: Children, right: Children): Children =>
  m('.toolbar-transfer', [left, middle, right]);

/** The row to select after the row at `index` leaves a list of `length` entries. */
const selectionAfterRemove = (index: number, length: number): number | undefined =>
  length === 0 ? undefined : Math.min(index, length - 1);

/** Where a new entry goes: below the anchor row, or at the bottom when there is none. */
const insertionIndex = (anchor: number | undefined, length: number): number =>
  anchor === undefined ? length : Math.min(anchor + 1, length);

/** Copy of `items` with the entry at `from` moved to `to`. */
const moveItem = <T>(items: readonly T[], from: number, to: number): T[] => {
  const next = [...items];
  const [moved] = next.splice(from, 1);
  if (moved === undefined) return next;
  next.splice(Math.min(Math.max(to, 0), next.length), 0, moved);
  return next;
};

/** Copy of `items` without the entry at `index`. */
const withoutItem = <T>(items: readonly T[], index: number): T[] =>
  items.filter((_, i) => i !== index);

/** Copy of `items` with `entry` inserted at `index`. */
const withItem = <T>(items: readonly T[], index: number, entry: T): T[] => {
  const next = [...items];
  next.splice(index, 0, entry);
  return next;
};

/**
 * Editor for the window toolbar's entries and the sidebar's command entries. Every change saves at
 * once through the client, so the bar updates without waiting for the settings Save button.
 *
 * The toolbar is two lists: the bar, and More actions, which fill whatever room the bar leaves.
 */
export function ToolbarLayoutEditor(): m.Component<ToolbarLayoutEditorAttrs> {
  let layout: ToolbarLayout = DEFAULT_TOOLBAR_LAYOUT;
  let bar: ListState = {};
  let more: ListState = {};
  /** The toolbar list the arrows act on: whichever one the person selected last. */
  let focus: 'bar' | 'more' = 'bar';
  let toolbarRight: string | undefined;
  let sidebar: ListState = {};
  let sidebarRight: string | undefined;
  /** Narrows both Available lists to the commands whose names contain this text. */
  let filter = '';
  let customised = false;
  let loaded = false;
  let error: string | undefined;

  /** Shows the edit at once and hands it to the settings editor, which saves it on Save. */
  const stageLayout =
    (attrs: ToolbarLayoutEditorAttrs) =>
    (next: ToolbarLayout): void => {
      layout = next;
      customised = true;
      error = undefined;
      attrs.onDraftChange({ layout: next, reset: false });
    };

  const stageLists = (attrs: ToolbarLayoutEditorAttrs, lists: ToolbarLists): void =>
    stageLayout(attrs)(buildToolbarLayout(layout, lists));

  const selectToolbar = (list: 'bar' | 'more', index: number): void => {
    focus = list;
    if (list === 'bar') bar = { selected: index, last: index };
    else more = { selected: index, last: index };
  };

  const toolbarAvailable = (attrs: ToolbarLayoutEditorAttrs, lists: ToolbarLists): Option[] => {
    const placed = new Set([
      ...lists.bar.flatMap((item) => (item.kind === 'action' ? [item.actionId] : [])),
      ...lists.more.map((item) => item.actionId),
    ]);
    const options: Option[] = placeableActionIds(attrs.actions)
      .filter((id) => !placed.has(id))
      .map((id) => ({
        value: `${ACTION_PREFIX}${id}`,
        name: toolbarActionLabel(id, attrs.actions),
        icon: actionIcon(id),
      }));
    // Separators are always available, so any number can be added to the bar.
    options.push({
      value: SEPARATOR_VALUE,
      name: t('settings', 'toolbarEditorSeparator'),
      icon: separatorGlyph(),
    });
    return options;
  };

  /** Label mode for the selected action, in whichever toolbar list has the focus. */
  const labelControl = (attrs: ToolbarLayoutEditorAttrs, lists: ToolbarLists): Children => {
    const index = (focus === 'bar' ? bar : more).selected;
    if (index === undefined) return undefined;
    const item = focus === 'bar' ? lists.bar[index] : lists.more[index];
    if (item?.kind !== 'action') return undefined;
    const setLabels = (labels: ToolbarLabelMode): void => {
      const changed: ToolbarActionItem = { ...item, labels };
      if (focus === 'bar') {
        stageLists(attrs, {
          bar: lists.bar.map((entry, i) => (i === index ? changed : entry)),
          more: lists.more,
        });
      } else {
        stageLists(attrs, {
          bar: lists.bar,
          more: lists.more.map((entry, i) => (i === index ? changed : entry)),
        });
      }
    };
    return m('label.toolbar-transfer-label', [
      m('span', t('settings', 'toolbarEditorLabels')),
      m(
        'select',
        {
          value: item.labels,
          onchange: (event: Event) =>
            setLabels((event.target as HTMLSelectElement).value as ToolbarLabelMode),
        },
        [
          m('option', { value: 'icon' }, t('settings', 'toolbarEditorLabelsIconOnly')),
          m('option', { value: 'icon-text' }, t('settings', 'toolbarEditorLabelsIconText')),
        ],
      ),
    ]);
  };

  /** The Available options whose names match the filter, case-insensitively. */
  const matchingOptions = (options: readonly Option[]): Option[] => {
    const query = filter.trim().toLowerCase();
    return query === ''
      ? [...options]
      : options.filter((o) => o.name.toLowerCase().includes(query));
  };

  const toolbarView = (attrs: ToolbarLayoutEditorAttrs): Children => {
    const lists = shownToolbarLists({
      layout,
      saved: customised,
      compact: attrs.compact,
      visibleCount: attrs.visibleCount,
    });
    const empty = t('settings', 'toolbarEditorEmpty');
    const barItems = lists.bar;
    const moreItems = lists.more;
    const focused = focus === 'bar' ? bar : more;
    const barSelectedAction =
      bar.selected !== undefined && barItems[bar.selected]?.kind === 'action';
    const moreSelected = more.selected !== undefined;

    const left = m('.toolbar-transfer-stack', [
      listColumn({
        title: t('settings', 'toolbarEditorCurrent'),
        entries: barItems.map((item) => barEntry(attrs, item)),
        state: bar,
        empty,
        onSelect: (index) => selectToolbar('bar', index),
        onMove: (delta) => {
          const from = bar.selected;
          if (from === undefined) return;
          const to = from + delta;
          bar = { selected: to, last: to };
          focus = 'bar';
          stageLists(attrs, { bar: moveItem(barItems, from, to), more: moreItems });
        },
      }),
      listColumn({
        title: t('settings', 'toolbarEditorMoreTitle'),
        entries: moreItems.map((item) => moreEntry(attrs, item)),
        state: more,
        empty,
        onSelect: (index) => selectToolbar('more', index),
        onMove: (delta) => {
          const from = more.selected;
          if (from === undefined) return;
          const to = from + delta;
          more = { selected: to, last: to };
          focus = 'more';
          stageLists(attrs, { bar: barItems, more: moveItem(moreItems, from, to) });
        },
        footer: labelControl(attrs, lists),
      }),
    ]);

    const middle = transferButtons({
      canAdd: toolbarRight !== undefined,
      canRemove: focused.selected !== undefined,
      onAdd: () => {
        const value = toolbarRight;
        if (value === undefined) return;
        // Separators belong to the bar; actions go into whichever toolbar list has the focus.
        if (value === SEPARATOR_VALUE) {
          const at = insertionIndex(bar.last, barItems.length);
          stageLists(attrs, {
            bar: withItem<ToolbarLayoutItem>(barItems, at, { kind: 'separator' }),
            more: moreItems,
          });
          selectToolbar('bar', at);
          return;
        }
        const actionId = value.slice(ACTION_PREFIX.length);
        const item: ToolbarActionItem = { kind: 'action', actionId, labels: 'icon' };
        toolbarRight = undefined;
        if (focus === 'bar') {
          const at = insertionIndex(bar.last, barItems.length);
          stageLists(attrs, {
            bar: withItem<ToolbarLayoutItem>(barItems, at, item),
            more: moreItems,
          });
          selectToolbar('bar', at);
        } else {
          const at = insertionIndex(more.last, moreItems.length);
          stageLists(attrs, { bar: barItems, more: withItem(moreItems, at, item) });
          selectToolbar('more', at);
        }
      },
      onRemove: () => {
        const index = focused.selected;
        if (index === undefined) return;
        if (focus === 'bar') {
          bar = { selected: selectionAfterRemove(index, barItems.length - 1), last: bar.last };
          stageLists(attrs, { bar: withoutItem(barItems, index), more: moreItems });
        } else {
          more = { selected: selectionAfterRemove(index, moreItems.length - 1), last: more.last };
          stageLists(attrs, { bar: barItems, more: withoutItem(moreItems, index) });
        }
      },
      extra: [
        m(
          'button.btn-small.toolbar-transfer-to-more',
          {
            type: 'button',
            title: t('settings', 'toolbarEditorToMore'),
            disabled: !barSelectedAction,
            onclick: () => {
              const index = bar.selected;
              const item = index === undefined ? undefined : barItems[index];
              if (index === undefined || item?.kind !== 'action') return;
              const at = insertionIndex(more.last, moreItems.length);
              bar = { selected: selectionAfterRemove(index, barItems.length - 1), last: bar.last };
              stageLists(attrs, {
                bar: withoutItem(barItems, index),
                more: withItem(moreItems, at, item),
              });
              selectToolbar('more', at);
            },
          },
          t('settings', 'toolbarEditorToMore'),
        ),
        m(
          'button.btn-small.toolbar-transfer-to-bar',
          {
            type: 'button',
            title: t('settings', 'toolbarEditorToBar'),
            disabled: !moreSelected,
            onclick: () => {
              const index = more.selected;
              const item = index === undefined ? undefined : moreItems[index];
              if (index === undefined || item === undefined) return;
              const at = insertionIndex(bar.last, barItems.length);
              more = {
                selected: selectionAfterRemove(index, moreItems.length - 1),
                last: more.last,
              };
              stageLists(attrs, {
                bar: withItem<ToolbarLayoutItem>(barItems, at, item),
                more: withoutItem(moreItems, index),
              });
              selectToolbar('bar', at);
            },
          },
          t('settings', 'toolbarEditorToBar'),
        ),
      ],
    });

    const right = availableColumn(
      t('settings', 'toolbarEditorAvailable'),
      matchingOptions(toolbarAvailable(attrs, lists)),
      toolbarRight,
      (value) => {
        toolbarRight = value;
      },
    );
    return transfer(left, middle, right);
  };

  const sidebarEntry = (attrs: ToolbarLayoutEditorAttrs, index: number): Entry => {
    const entry = layout.sidebar[index];
    if (entry === undefined) return { name: '', icon: undefined };
    if (entry.kind === 'separator') {
      return { name: t('settings', 'toolbarEditorSeparator'), icon: separatorGlyph() };
    }
    if (entry.kind === 'action') {
      return {
        name: toolbarActionLabel(entry.actionId, attrs.actions),
        icon: actionIcon(entry.actionId),
      };
    }
    return {
      name:
        attrs.favourites.find((favourite) => favourite.location.uri === entry.locationUri)?.label ??
        entry.locationUri,
      icon: favouriteStarFilledIcon(),
    };
  };

  const sidebarAvailable = (attrs: ToolbarLayoutEditorAttrs): Option[] => {
    const listed = new Set(layout.sidebar.map(sidebarEntryKey));
    return [
      // Separators are always available: any number can end a group.
      {
        value: SEPARATOR_VALUE,
        name: t('settings', 'toolbarEditorSeparator'),
        icon: separatorGlyph(),
      },
      ...attrs.actions
        .filter((action) => !listed.has(sidebarEntryKey({ kind: 'action', actionId: action.id })))
        .map((action) => ({
          value: `${ACTION_PREFIX}${action.id}`,
          name: action.title,
          icon: actionIcon(action.id),
        })),
      ...attrs.favourites
        .filter(
          (favourite) =>
            !listed.has(
              sidebarEntryKey({ kind: 'favourite', locationUri: favourite.location.uri }),
            ),
        )
        .map((favourite) => ({
          value: `${FAVOURITE_PREFIX}${favourite.location.uri}`,
          name: favourite.label,
          icon: favouriteStarFilledIcon(),
        })),
    ];
  };

  const sidebarView = (attrs: ToolbarLayoutEditorAttrs): Children => {
    const left = listColumn({
      title: t('settings', 'toolbarEditorSidebarCurrent'),
      entries: layout.sidebar.map((_, index) => sidebarEntry(attrs, index)),
      state: sidebar,
      empty: t('settings', 'toolbarEditorEmpty'),
      onSelect: (index) => {
        sidebar = { selected: index, last: index };
      },
      onMove: (delta) => {
        const from = sidebar.selected;
        if (from === undefined) return;
        const to = from + delta;
        sidebar = { selected: to, last: to };
        stageLayout(attrs)(moveSidebarEntry(layout, from, to));
      },
    });
    const middle = transferButtons({
      canAdd: sidebarRight !== undefined,
      canRemove: sidebar.selected !== undefined,
      onAdd: () => {
        const value = sidebarRight;
        if (value === undefined) return;
        const at = insertionIndex(sidebar.last, layout.sidebar.length);
        const entry: SidebarEntry =
          value === SEPARATOR_VALUE
            ? { kind: 'separator' }
            : value.startsWith(ACTION_PREFIX)
              ? { kind: 'action', actionId: value.slice(ACTION_PREFIX.length) }
              : { kind: 'favourite', locationUri: value.slice(FAVOURITE_PREFIX.length) };
        sidebar = { selected: at, last: at };
        // A separator stays selected on the right, so several can be added in a row.
        sidebarRight = value === SEPARATOR_VALUE ? value : undefined;
        stageLayout(attrs)(insertSidebarEntry(layout, entry, at));
      },
      onRemove: () => {
        const index = sidebar.selected;
        if (index === undefined) return;
        const next = removeSidebarEntry(layout, index);
        sidebar = {
          selected: selectionAfterRemove(index, next.sidebar.length),
          last: sidebar.last,
        };
        stageLayout(attrs)(next);
      },
    });
    const right = availableColumn(
      t('settings', 'toolbarEditorSidebarAvailable'),
      matchingOptions(sidebarAvailable(attrs)),
      sidebarRight,
      (value) => {
        sidebarRight = value;
      },
    );
    return transfer(left, middle, right);
  };

  return {
    oninit: ({ attrs }) => {
      void attrs.client
        .getToolbarLayout()
        .then((stored) => {
          if (stored !== undefined) {
            layout = stored;
            customised = true;
          }
        })
        .catch(() => {
          error = t('settings', 'toolbarEditorSaveFailed');
        })
        .finally(() => {
          loaded = true;
          m.redraw();
        });
    },
    view: ({ attrs }) =>
      m('.toolbar-layout-editor', [
        m('h4', t('settings', 'toolbarEditorTitle')),
        m('p.toolbar-editor-help', t('settings', 'toolbarEditorHelp')),
        m('input.toolbar-editor-filter', {
          type: 'search',
          placeholder: t('settings', 'toolbarEditorFilter'),
          'aria-label': t('settings', 'toolbarEditorFilter'),
          value: filter,
          oninput: (event: Event) => {
            filter = (event.target as HTMLInputElement).value;
          },
        }),
        !loaded
          ? undefined
          : [
              toolbarView(attrs),
              m('h4', t('settings', 'toolbarEditorSidebarTitle')),
              m('p.toolbar-editor-help', t('settings', 'toolbarEditorSidebarHelp')),
              sidebarView(attrs),
              m(
                'button.btn-small',
                {
                  type: 'button',
                  disabled: !customised,
                  onclick: () => {
                    layout = DEFAULT_TOOLBAR_LAYOUT;
                    customised = false;
                    error = undefined;
                    bar = {};
                    more = {};
                    sidebar = {};
                    toolbarRight = undefined;
                    sidebarRight = undefined;
                    attrs.onDraftChange({ layout: DEFAULT_TOOLBAR_LAYOUT, reset: true });
                  },
                },
                t('settings', 'toolbarEditorReset'),
              ),
            ],
        error === undefined ? undefined : m('p.toolbar-editor-error', { role: 'alert' }, error),
      ]),
  };
}
