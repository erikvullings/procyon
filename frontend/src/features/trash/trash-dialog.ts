import m, { type FactoryComponent } from 'mithril';

import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import type { TrashItem } from '../../models';

export interface TrashClient {
  getTrash(): Promise<TrashItem[]>;
  restoreTrashItems(ids: readonly string[]): Promise<void>;
  purgeTrashItems(ids: readonly string[]): Promise<{ removed: number }>;
}

export interface TrashDialogAttrs {
  readonly open: boolean;
  readonly client: TrashClient;
  readonly onClose: () => void;
}

/** Rows rendered at most (newest first); emptying still covers every item. */
const SHOWN = 500;

/** The native path of a `file:` URI, for display. */
function folderOf(uri: string): string {
  const path = decodeURIComponent(uri.replace(/^file:\/\//, ''));
  return path.slice(0, path.lastIndexOf('/')) || '/';
}

/** The system trash (task 0496): restore items, or empty it after a confirmation. */
export const TrashDialog: FactoryComponent<TrashDialogAttrs> = () => {
  let items: readonly TrashItem[] | undefined;
  let failure: string | undefined;
  let confirming = false;
  let busy = false;
  let wasOpen = false;

  const reason = (error: unknown): string =>
    error instanceof Error ? error.message : String(error);

  async function load(client: TrashClient): Promise<void> {
    try {
      items = await client.getTrash();
    } catch (error) {
      items = [];
      failure = reason(error);
    }
    m.redraw();
  }

  async function run(client: TrashClient, change: () => Promise<unknown>): Promise<void> {
    if (busy) return;
    busy = true;
    failure = undefined;
    try {
      await change();
    } catch (error) {
      failure = reason(error);
    }
    confirming = false;
    await load(client);
    busy = false;
    m.redraw();
  }

  function track(attrs: TrashDialogAttrs): void {
    if (attrs.open && !wasOpen) {
      items = undefined;
      failure = undefined;
      confirming = false;
      void load(attrs.client);
    }
    wasOpen = attrs.open;
  }

  function row(item: TrashItem, client: TrashClient): m.Vnode {
    return m('tr', { key: item.id }, [
      m('td', item.name),
      m('td', item.originalLocation === undefined ? '' : folderOf(item.originalLocation.uri)),
      m('td', item.deletedAt?.replace('T', ' ') ?? ''),
      m(
        'td.right-align',
        m(
          'button.btn-flat',
          {
            type: 'button',
            disabled: busy || item.originalLocation === undefined,
            onclick: () => void run(client, () => client.restoreTrashItems([item.id])),
          },
          t('trash', 'restore'),
        ),
      ),
    ]);
  }

  /**
   * Confirming is a separate step with its own buttons: the button that asked stays put but
   * disabled, and the second click of a double-click (`detail > 1`) never confirms, even if the
   * dialog has shifted under the pointer.
   */
  function emptying(client: TrashClient, all: readonly TrashItem[]): m.Children {
    return [
      m(
        'button.btn-flat',
        {
          type: 'button',
          disabled: busy || confirming,
          onclick: () => {
            confirming = true;
          },
        },
        t('trash', 'emptyTrash'),
      ),
      confirming
        ? m('.fm-trash-confirm', [
            m(
              'button.btn-flat',
              {
                type: 'button',
                disabled: busy,
                onclick: () => {
                  confirming = false;
                },
              },
              t('button', 'cancel'),
            ),
            m(
              'button.btn-flat',
              {
                type: 'button',
                disabled: busy,
                onclick: (event: MouseEvent) => {
                  if (event.detail > 1) return;
                  void run(client, () => client.purgeTrashItems(all.map((item) => item.id)));
                },
              },
              t('trash', 'confirmEmpty', { count: all.length }),
            ),
          ])
        : undefined,
    ];
  }

  function body(client: TrashClient): m.Children {
    if (items === undefined) return m('p', t('trash', 'loading'));
    const all = items;
    return [
      failure === undefined ? undefined : m('p.fm-path-error', { role: 'alert' }, failure),
      all.length === 0
        ? m('p', t('trash', 'empty'))
        : [
            m('table.fm-trash-items', [
              m(
                'thead',
                m('tr', [
                  m('th', t('trash', 'name')),
                  m('th', t('trash', 'from')),
                  m('th', t('trash', 'deleted')),
                  m('th'),
                ]),
              ),
              m(
                'tbody',
                all.slice(0, SHOWN).map((item) => row(item, client)),
              ),
            ]),
            all.length > SHOWN
              ? m('p', t('trash', 'shown', { shown: SHOWN, total: all.length }))
              : undefined,
            emptying(client, all),
          ],
    ];
  }

  return {
    oninit: ({ attrs }) => track(attrs),
    onbeforeupdate: ({ attrs }) => {
      track(attrs);
    },
    view: ({ attrs }) =>
      m(LazyModalPanel, {
        title: t('trash', 'title'),
        className: 'fm-dense-modal fm-trash-modal',
        description: attrs.open ? m('.fm-trash', body(attrs.client)) : undefined,
        isOpen: attrs.open,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        buttons: [{ label: t('button', 'close'), onclick: attrs.onClose }],
      }),
  };
};
