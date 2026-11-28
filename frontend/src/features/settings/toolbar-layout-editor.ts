import m, { type Children } from 'mithril';
import './toolbar-layout-editor.css';
import type { ToolbarLayoutClient } from '../../api/client/toolbar-layout-client';
import { t } from '../../i18n';
import type { ActionDescriptor, FavouriteLocation } from '../../models';
import {
  addSidebarEntry,
  addToolbarAction,
  DEFAULT_TOOLBAR_LAYOUT,
  insertToolbarItem,
  moveSidebarEntry,
  moveToolbarItem,
  removeSidebarEntry,
  removeToolbarItem,
  setToolbarLabelMode,
  sidebarEntryKey,
  type ToolbarLabelMode,
  type ToolbarLayout,
} from '../../models/toolbar-layout';

export interface ToolbarLayoutEditorAttrs {
  readonly client: ToolbarLayoutClient;
  /** Registered actions, which any toolbar or sidebar entry may name. */
  readonly actions: readonly ActionDescriptor[];
  /** Saved favourite locations, which the sidebar may list. */
  readonly favourites: readonly FavouriteLocation[];
  /** Told after each save, with `undefined` once the shipped default applies again. */
  readonly onChanged: (layout: ToolbarLayout | undefined) => void;
}

/** Built-in toolbar controls and their display names, which the shell renders itself. */
const BUILT_IN_LABELS: Readonly<Record<string, () => string>> = {
  'client.back': () => t('shell', 'back'),
  'client.forward': () => t('shell', 'forward'),
  'core.parent': () => t('shell', 'parentDirectory'),
  'core.findFiles': () => t('shell', 'findFiles'),
  'client.searchKnowledge': () => t('knowledgeSearch', 'openTitle'),
  'client.exploreThemes': () => t('themes', 'openTitle'),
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

type Listed = { readonly value: string; readonly label: string };

const optionsWithPlaceholder = (placeholder: string, options: readonly Listed[]): Children => [
  m('option', { value: '', disabled: true, selected: true }, placeholder),
  ...options.map((option) => m('option', { value: option.value }, option.label)),
];

/**
 * Editor for the window toolbar's entries and the sidebar's command entries. Every change saves at
 * once through the client, so the bar updates without waiting for the settings Save button.
 */
export function ToolbarLayoutEditor(): m.Component<ToolbarLayoutEditorAttrs> {
  let layout: ToolbarLayout = DEFAULT_TOOLBAR_LAYOUT;
  let customised = false;
  let loaded = false;
  let error: string | undefined;

  const apply = (
    attrs: ToolbarLayoutEditorAttrs,
    next: ToolbarLayout,
    persist: () => Promise<ToolbarLayout | undefined>,
  ): void => {
    layout = next;
    error = undefined;
    void persist()
      .then((stored) => {
        customised = stored !== undefined;
        attrs.onChanged(stored);
      })
      .catch(() => {
        error = t('settings', 'toolbarEditorSaveFailed');
      })
      .finally(() => m.redraw());
  };

  const saveLayout =
    (attrs: ToolbarLayoutEditorAttrs) =>
    (next: ToolbarLayout): void =>
      apply(attrs, next, () => attrs.client.saveToolbarLayout(next));

  const itemRow = (attrs: ToolbarLayoutEditorAttrs, index: number): Children => {
    const item = layout.items[index];
    if (item === undefined) return undefined;
    const last = layout.items.length - 1;
    const name =
      item.kind === 'action'
        ? toolbarActionLabel(item.actionId, attrs.actions)
        : item.kind === 'separator'
          ? t('settings', 'toolbarEditorSeparator')
          : t('settings', 'toolbarEditorOverflow');
    return m('.toolbar-editor-row', [
      m('span.toolbar-editor-name', name),
      item.kind === 'action'
        ? m(
            'select.toolbar-editor-labels',
            {
              'aria-label': t('settings', 'toolbarEditorLabels'),
              onchange: (event: Event) =>
                saveLayout(attrs)(
                  setToolbarLabelMode(
                    layout,
                    index,
                    (event.target as HTMLSelectElement).value as ToolbarLabelMode,
                  ),
                ),
            },
            [
              m(
                'option',
                { value: 'icon', selected: item.labels === 'icon' },
                t('settings', 'toolbarEditorLabelsIconOnly'),
              ),
              m(
                'option',
                { value: 'icon-text', selected: item.labels === 'icon-text' },
                t('settings', 'toolbarEditorLabelsIconText'),
              ),
            ],
          )
        : undefined,
      m(
        'button.btn-small',
        {
          type: 'button',
          disabled: index === 0,
          onclick: () => saveLayout(attrs)(moveToolbarItem(layout, index, index - 1)),
        },
        t('settings', 'toolbarEditorMoveUp'),
      ),
      m(
        'button.btn-small',
        {
          type: 'button',
          disabled: index === last,
          onclick: () => saveLayout(attrs)(moveToolbarItem(layout, index, index + 1)),
        },
        t('settings', 'toolbarEditorMoveDown'),
      ),
      m(
        'button.btn-small',
        { type: 'button', onclick: () => saveLayout(attrs)(removeToolbarItem(layout, index)) },
        t('settings', 'toolbarEditorRemove'),
      ),
    ]);
  };

  const addItemSelect = (attrs: ToolbarLayoutEditorAttrs): Children => {
    const placed = new Set(
      layout.items.flatMap((item) => (item.kind === 'action' ? [item.actionId] : [])),
    );
    const options: Listed[] = placeableActionIds(attrs.actions)
      .filter((id) => !placed.has(id))
      .map((id) => ({ value: `action:${id}`, label: toolbarActionLabel(id, attrs.actions) }));
    options.push({ value: 'separator', label: t('settings', 'toolbarEditorSeparator') });
    if (!layout.items.some((item) => item.kind === 'overflow')) {
      options.push({ value: 'overflow', label: t('settings', 'toolbarEditorOverflow') });
    }
    return m(
      'select.toolbar-editor-add',
      {
        'aria-label': t('settings', 'toolbarEditorAdd'),
        onchange: (event: Event) => {
          const select = event.target as HTMLSelectElement;
          const value = select.value;
          select.value = '';
          if (value.startsWith('action:')) {
            saveLayout(attrs)(addToolbarAction(layout, value.slice('action:'.length)));
          } else if (value === 'separator') {
            saveLayout(attrs)(insertToolbarItem(layout, { kind: 'separator' }));
          } else if (value === 'overflow') {
            saveLayout(attrs)(insertToolbarItem(layout, { kind: 'overflow' }));
          }
        },
      },
      optionsWithPlaceholder(t('settings', 'toolbarEditorAddPlaceholder'), options),
    );
  };

  const sidebarSection = (attrs: ToolbarLayoutEditorAttrs): Children => {
    const listed = new Set(layout.sidebar.map(sidebarEntryKey));
    const options: Listed[] = [
      ...attrs.actions
        .filter((action) => !listed.has(sidebarEntryKey({ kind: 'action', actionId: action.id })))
        .map((action) => ({ value: `action:${action.id}`, label: action.title })),
      ...attrs.favourites
        .filter(
          (favourite) =>
            !listed.has(
              sidebarEntryKey({ kind: 'favourite', locationUri: favourite.location.uri }),
            ),
        )
        .map((favourite) => ({
          value: `favourite:${favourite.location.uri}`,
          label: favourite.label,
        })),
    ];
    return m('.toolbar-editor-sidebar', [
      m('h4', t('settings', 'toolbarEditorSidebarTitle')),
      m('p.toolbar-editor-help', t('settings', 'toolbarEditorSidebarHelp')),
      layout.sidebar.length === 0
        ? m('p.toolbar-editor-empty', t('settings', 'toolbarEditorEmpty'))
        : layout.sidebar.map((entry, index) =>
            m('.toolbar-editor-row', [
              m(
                'span.toolbar-editor-name',
                entry.kind === 'action'
                  ? toolbarActionLabel(entry.actionId, attrs.actions)
                  : (attrs.favourites.find(
                      (favourite) => favourite.location.uri === entry.locationUri,
                    )?.label ?? entry.locationUri),
              ),
              m(
                'button.btn-small',
                {
                  type: 'button',
                  disabled: index === 0,
                  onclick: () => saveLayout(attrs)(moveSidebarEntry(layout, index, index - 1)),
                },
                t('settings', 'toolbarEditorMoveUp'),
              ),
              m(
                'button.btn-small',
                {
                  type: 'button',
                  disabled: index === layout.sidebar.length - 1,
                  onclick: () => saveLayout(attrs)(moveSidebarEntry(layout, index, index + 1)),
                },
                t('settings', 'toolbarEditorMoveDown'),
              ),
              m(
                'button.btn-small',
                {
                  type: 'button',
                  onclick: () => saveLayout(attrs)(removeSidebarEntry(layout, index)),
                },
                t('settings', 'toolbarEditorRemove'),
              ),
            ]),
          ),
      m(
        'select.toolbar-editor-add',
        {
          'aria-label': t('settings', 'toolbarEditorSidebarAdd'),
          onchange: (event: Event) => {
            const select = event.target as HTMLSelectElement;
            const value = select.value;
            select.value = '';
            if (value.startsWith('action:')) {
              saveLayout(attrs)(
                addSidebarEntry(layout, {
                  kind: 'action',
                  actionId: value.slice('action:'.length),
                }),
              );
            } else if (value.startsWith('favourite:')) {
              saveLayout(attrs)(
                addSidebarEntry(layout, {
                  kind: 'favourite',
                  locationUri: value.slice('favourite:'.length),
                }),
              );
            }
          },
        },
        optionsWithPlaceholder(t('settings', 'toolbarEditorAddPlaceholder'), options),
      ),
    ]);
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
        !loaded
          ? undefined
          : [
              ...layout.items.map((_, index) => itemRow(attrs, index)),
              layout.items.length === 0
                ? m('p.toolbar-editor-empty', t('settings', 'toolbarEditorEmpty'))
                : undefined,
              addItemSelect(attrs),
              sidebarSection(attrs),
              m(
                'button.btn-small',
                {
                  type: 'button',
                  disabled: !customised,
                  onclick: () =>
                    void attrs.client
                      .resetToolbarLayout()
                      .then(() => {
                        layout = DEFAULT_TOOLBAR_LAYOUT;
                        customised = false;
                        error = undefined;
                        attrs.onChanged(undefined);
                      })
                      .catch(() => {
                        error = t('settings', 'toolbarEditorSaveFailed');
                      })
                      .finally(() => m.redraw()),
                },
                t('settings', 'toolbarEditorReset'),
              ),
            ],
        error === undefined ? undefined : m('p.toolbar-editor-error', { role: 'alert' }, error),
      ]),
  };
}
