/**
 * Serializable, versioned description of the window toolbar and its sidebar: an ordered list of
 * toolbar entries (registered action ids, separators, and one overflow marker) plus the sidebar's
 * custom command entries. Pure data, so the same layout drives the browser and Tauri hosts and
 * round-trips through the settings document unchanged.
 */

export const TOOLBAR_LAYOUT_VERSION = 1;

export type ToolbarLabelMode = 'icon' | 'icon-text';

export type ToolbarLayoutItem =
  | { readonly kind: 'action'; readonly actionId: string; readonly labels: ToolbarLabelMode }
  | { readonly kind: 'separator' }
  /** Everything after this marker moves into the toolbar's overflow menu. */
  | { readonly kind: 'overflow' };

/**
 * One sidebar entry: a registered command, a favourite location (named by its URI), or a separator
 * that ends one group of them and starts the next.
 */
export type SidebarEntry =
  | { readonly kind: 'action'; readonly actionId: string }
  | { readonly kind: 'favourite'; readonly locationUri: string }
  | { readonly kind: 'separator' };

export interface ToolbarLayout {
  readonly version: typeof TOOLBAR_LAYOUT_VERSION;
  readonly items: readonly ToolbarLayoutItem[];
  /** Sidebar entries, in display order. */
  readonly sidebar: readonly SidebarEntry[];
}

/**
 * Identity of a sidebar entry, so the same command or favourite is listed once. Every separator has
 * the same key, so callers that list each entry once must let separators repeat.
 */
export const sidebarEntryKey = (entry: SidebarEntry): string => {
  if (entry.kind === 'separator') return 'separator';
  return entry.kind === 'action' ? `action:${entry.actionId}` : `favourite:${entry.locationUri}`;
};

export interface ToolbarLayoutRead {
  readonly layout: ToolbarLayout;
  /** Written by a newer build: the caller must keep the stored document rather than overwrite it. */
  readonly newerVersion: boolean;
}

const action = (actionId: string, labels: ToolbarLabelMode = 'icon'): ToolbarLayoutItem => ({
  kind: 'action',
  actionId,
  labels,
});
const separator: ToolbarLayoutItem = { kind: 'separator' };
const overflow: ToolbarLayoutItem = { kind: 'overflow' };

/**
 * The toolbar as the shell draws it at normal width, in order. Navigation first, then search and the
 * workspace-level controls. Changing it changes every default install.
 */
export const DEFAULT_TOOLBAR_LAYOUT: ToolbarLayout = {
  version: TOOLBAR_LAYOUT_VERSION,
  items: [
    action('client.back'),
    action('client.forward'),
    action('core.parent'),
    separator,
    action('core.findFiles'),
    action('client.searchKnowledge'),
    action('client.exploreThemes'),
    separator,
    action('client.basketAdd'),
    action('client.basketToggle'),
    separator,
    action('core.compareDirectories'),
    action('client.syncBrowsing'),
    action('core.palette'),
  ],
  sidebar: [],
};

const MAX_SIDEBAR_ENTRIES = 64;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const parseItem = (value: unknown): ToolbarLayoutItem | undefined => {
  if (!isRecord(value)) return undefined;
  if (value.kind === 'separator') return separator;
  if (value.kind === 'overflow') return overflow;
  if (value.kind !== 'action') return undefined;
  const actionId = value.actionId;
  const labels = value.labels;
  if (typeof actionId !== 'string' || actionId.length === 0) return undefined;
  if (labels !== 'icon' && labels !== 'icon-text') return undefined;
  return action(actionId, labels);
};

const parseSidebarEntry = (value: unknown): SidebarEntry | undefined => {
  if (!isRecord(value)) return undefined;
  if (value.kind === 'separator') return { kind: 'separator' };
  if (value.kind === 'action') {
    const actionId = value.actionId;
    return typeof actionId === 'string' && actionId.length > 0
      ? { kind: 'action', actionId }
      : undefined;
  }
  if (value.kind === 'favourite') {
    const locationUri = value.locationUri;
    return typeof locationUri === 'string' && locationUri.length > 0
      ? { kind: 'favourite', locationUri }
      : undefined;
  }
  return undefined;
};

const parseSidebar = (value: unknown): SidebarEntry[] => {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const entries: SidebarEntry[] = [];
  for (const raw of value) {
    const entry = parseSidebarEntry(raw);
    if (entry === undefined) continue;
    // A separator may repeat; a command or favourite is listed once.
    if (entry.kind !== 'separator') {
      const key = sidebarEntryKey(entry);
      if (seen.has(key)) continue;
      seen.add(key);
    }
    entries.push(entry);
    if (entries.length === MAX_SIDEBAR_ENTRIES) break;
  }
  return entries;
};

/**
 * Reads a stored layout. Malformed documents fall back to the default; malformed items are dropped,
 * a repeated action keeps only its first placement, and only the first overflow marker is kept, so
 * a hand-edited file cannot break the bar.
 */
export const readToolbarLayout = (value: unknown): ToolbarLayoutRead => {
  if (!isRecord(value) || !Array.isArray(value.items)) {
    return { layout: DEFAULT_TOOLBAR_LAYOUT, newerVersion: false };
  }
  const version = value.version;
  if (typeof version === 'number' && version > TOOLBAR_LAYOUT_VERSION) {
    return { layout: DEFAULT_TOOLBAR_LAYOUT, newerVersion: true };
  }
  const seen = new Set<string>();
  let sawOverflow = false;
  const items: ToolbarLayoutItem[] = [];
  for (const raw of value.items) {
    const item = parseItem(raw);
    if (item === undefined) continue;
    if (item.kind === 'action') {
      if (seen.has(item.actionId)) continue;
      seen.add(item.actionId);
    }
    if (item.kind === 'overflow') {
      if (sawOverflow) continue;
      sawOverflow = true;
    }
    items.push(item);
  }
  return {
    layout: { version: TOOLBAR_LAYOUT_VERSION, items, sidebar: parseSidebar(value.sidebar) },
    newerVersion: false,
  };
};

/** Appends an action, or inserts it at `index`. An action already placed is left where it is. */
export const addToolbarAction = (
  layout: ToolbarLayout,
  actionId: string,
  index?: number,
): ToolbarLayout => {
  if (layout.items.some((item) => item.kind === 'action' && item.actionId === actionId)) {
    return layout;
  }
  return insertToolbarItem(layout, action(actionId), index);
};

/** Appends a separator or the overflow marker, or inserts it at `index`. */
export const insertToolbarItem = (
  layout: ToolbarLayout,
  item: ToolbarLayoutItem,
  index?: number,
): ToolbarLayout => {
  if (item.kind === 'overflow' && layout.items.some((entry) => entry.kind === 'overflow')) {
    return layout;
  }
  const items = [...layout.items];
  const at = Math.min(Math.max(index ?? items.length, 0), items.length);
  items.splice(at, 0, item);
  return { ...layout, items };
};

export const removeToolbarItem = (layout: ToolbarLayout, index: number): ToolbarLayout => ({
  ...layout,
  items: layout.items.filter((_, position) => position !== index),
});

export const moveToolbarItem = (layout: ToolbarLayout, from: number, to: number): ToolbarLayout => {
  if (from === to) return layout;
  const items = [...layout.items];
  const [moved] = items.splice(from, 1);
  if (moved === undefined) return layout;
  items.splice(to, 0, moved);
  return { ...layout, items };
};

/** Changes an action's label mode. Separators have no label, so they are returned untouched. */
export const setToolbarLabelMode = (
  layout: ToolbarLayout,
  index: number,
  labels: ToolbarLabelMode,
): ToolbarLayout => {
  const target = layout.items[index];
  if (target === undefined || target.kind !== 'action' || target.labels === labels) return layout;
  const items = layout.items.map((item, position) =>
    position === index ? action(target.actionId, labels) : item,
  );
  return { ...layout, items };
};

/**
 * Inserts a sidebar entry at `index`, or appends it. One already listed is left where it is, and an
 * out-of-range index is clamped.
 */
export const insertSidebarEntry = (
  layout: ToolbarLayout,
  entry: SidebarEntry,
  index?: number,
): ToolbarLayout => {
  const key = sidebarEntryKey(entry);
  if (
    (entry.kind !== 'separator' &&
      layout.sidebar.some((listed) => sidebarEntryKey(listed) === key)) ||
    layout.sidebar.length >= MAX_SIDEBAR_ENTRIES
  ) {
    return layout;
  }
  const sidebar = [...layout.sidebar];
  const at = Math.min(Math.max(index ?? sidebar.length, 0), sidebar.length);
  sidebar.splice(at, 0, entry);
  return { ...layout, sidebar };
};

/**
 * The sidebar entries to draw: a separator needs a command on both sides, so one at the start or
 * the end, and the extra ones of a run, are left out. A hand-edited or half-edited list never shows
 * an empty group or a stray rule.
 */
export const visibleSidebarEntries = (entries: readonly SidebarEntry[]): SidebarEntry[] => {
  const shown: SidebarEntry[] = [];
  for (const entry of entries) {
    if (entry.kind === 'separator' && (shown.length === 0 || shown.at(-1)?.kind === 'separator')) {
      continue;
    }
    shown.push(entry);
  }
  while (shown.at(-1)?.kind === 'separator') shown.pop();
  return shown;
};

/** Appends a sidebar entry. One already listed is left where it is. */
export const addSidebarEntry = (layout: ToolbarLayout, entry: SidebarEntry): ToolbarLayout =>
  insertSidebarEntry(layout, entry);

export const removeSidebarEntry = (layout: ToolbarLayout, index: number): ToolbarLayout => ({
  ...layout,
  sidebar: layout.sidebar.filter((_, position) => position !== index),
});

export const moveSidebarEntry = (
  layout: ToolbarLayout,
  from: number,
  to: number,
): ToolbarLayout => {
  if (from === to) return layout;
  const sidebar = [...layout.sidebar];
  const [moved] = sidebar.splice(from, 1);
  if (moved === undefined) return layout;
  sidebar.splice(to, 0, moved);
  return { ...layout, sidebar };
};

/**
 * Splits the toolbar at its overflow marker: the entries that stay on the bar, and the action ids
 * that move into the overflow menu. Separators behind the marker have nowhere to go, so they drop.
 */
export const overflowSplit = (
  layout: ToolbarLayout,
): { inline: ToolbarLayoutItem[]; overflow: string[] } => {
  const marker = layout.items.findIndex((item) => item.kind === 'overflow');
  if (marker === -1) return { inline: [...layout.items], overflow: [] };
  const overflowed: string[] = [];
  for (const item of layout.items.slice(marker + 1)) {
    if (item.kind === 'action') overflowed.push(item.actionId);
  }
  return { inline: layout.items.slice(0, marker), overflow: overflowed };
};

/** A toolbar action entry, as stored in either list. */
export type ToolbarActionItem = Extract<ToolbarLayoutItem, { kind: 'action' }>;

/**
 * The toolbar as two lists: the entries on the bar (separators included) and the More actions, which
 * are the actions after the overflow marker. The bar keeps its order; More actions fill any room left
 * on the bar, and whatever does not fit goes into the menu.
 */
export interface ToolbarLists {
  readonly bar: readonly ToolbarLayoutItem[];
  readonly more: readonly ToolbarActionItem[];
}

export const splitToolbarLayout = (layout: ToolbarLayout): ToolbarLists => {
  const marker = layout.items.findIndex((item) => item.kind === 'overflow');
  if (marker === -1) return { bar: [...layout.items], more: [] };
  const more = layout.items
    .slice(marker + 1)
    .filter((item): item is ToolbarActionItem => item.kind === 'action');
  return { bar: layout.items.slice(0, marker), more };
};

/** Rebuilds a layout from its two lists. The marker is written only while More actions exist. */
export const buildToolbarLayout = (layout: ToolbarLayout, lists: ToolbarLists): ToolbarLayout => ({
  ...layout,
  items: [...lists.bar, ...(lists.more.length === 0 ? [] : [overflow, ...lists.more])],
});

/** The controls the compact bar keeps in view; everything else sits in its More menu. */
export const COMPACT_TOOLBAR_ACTION_IDS: readonly string[] = [
  'client.back',
  'client.forward',
  'core.parent',
  'core.findFiles',
  'core.palette',
];

/**
 * Splits the bar's candidates so that `visibleCount` actions stay inline and the rest become More
 * actions. Separators after the first More action drop, and a trailing separator is trimmed.
 */
const fitToolbarLists = (lists: ToolbarLists, visibleCount: number | undefined): ToolbarLists => {
  if (visibleCount === undefined) return lists;
  const bar: ToolbarLayoutItem[] = [];
  const more: ToolbarActionItem[] = [];
  let shown = 0;
  for (const item of [...lists.bar, ...lists.more]) {
    if (item.kind === 'action') {
      if (shown < visibleCount) {
        bar.push(item);
        shown += 1;
      } else {
        more.push(item);
      }
    } else if (more.length === 0) {
      bar.push(item);
    }
  }
  while (bar.at(-1)?.kind === 'separator') bar.pop();
  return { bar, more };
};

/** Keeps the compact controls on the bar and moves every other action into More actions. */
const compactToolbarLists = (lists: ToolbarLists): ToolbarLists => {
  const actions = [...lists.bar, ...lists.more].filter(
    (item): item is ToolbarActionItem => item.kind === 'action',
  );
  return {
    bar: actions.filter((item) => COMPACT_TOOLBAR_ACTION_IDS.includes(item.actionId)),
    more: actions.filter((item) => !COMPACT_TOOLBAR_ACTION_IDS.includes(item.actionId)),
  };
};

/**
 * The split the shell actually draws. A saved layout is fitted to the width measured at the last
 * render (`visibleCount`, undefined until measured). With nothing saved, compact mode keeps its
 * controls on the bar; the full bar keeps everything there.
 */
export const shownToolbarLists = (input: {
  readonly layout: ToolbarLayout;
  readonly saved: boolean;
  readonly compact: boolean;
  readonly visibleCount: number | undefined;
}): ToolbarLists => {
  const lists = splitToolbarLayout(input.layout);
  if (input.saved) return fitToolbarLists(lists, input.visibleCount);
  return input.compact ? compactToolbarLists(lists) : lists;
};

export const resetToolbarLayout = (): ToolbarLayout => DEFAULT_TOOLBAR_LAYOUT;

export const toolbarLayoutsEqual = (left: ToolbarLayout, right: ToolbarLayout): boolean =>
  left.items.length === right.items.length &&
  left.sidebar.length === right.sidebar.length &&
  left.sidebar.every(
    (entry, index) =>
      right.sidebar[index] !== undefined &&
      sidebarEntryKey(entry) === sidebarEntryKey(right.sidebar[index]),
  ) &&
  left.items.every((item, index) => {
    const other = right.items[index];
    if (other === undefined || other.kind !== item.kind) return false;
    if (item.kind !== 'action') return true;
    return (
      other.kind === 'action' && other.actionId === item.actionId && other.labels === item.labels
    );
  });
