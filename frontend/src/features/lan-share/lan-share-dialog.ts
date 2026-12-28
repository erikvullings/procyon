import m, { type FactoryComponent } from 'mithril';
import { Select, Switch } from 'mithril-materialized';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type { LanReceive, LanShare, Location, SharedLink } from '../../models';

/** The files to put on a web page: served by this computer, or by the server (task 0539). */
export interface LanShareRequest {
  readonly kind: 'lan' | 'server';
  readonly sources: readonly Location[];
  /** The folder files sent back could go to; only this computer's page takes files. */
  readonly folder?: Location | undefined;
}

export interface LanShareDialogAttrs {
  readonly request: LanShareRequest | undefined;
  readonly start: (
    request: LanShareRequest,
    minutes: number,
    receive: LanReceive | undefined,
  ) => Promise<unknown>;
  readonly list: (kind: LanShareRequest['kind']) => Promise<(SharedLink | LanShare)[]>;
  readonly stop: (kind: LanShareRequest['kind'], id: string) => Promise<void>;
  readonly onCopy: (url: string) => void;
  readonly onCancel: () => void;
}

const LAN_MINUTES = [15, 60, 480] as const;
const SERVER_MINUTES = [60, 1440, 10_080] as const;
const REFRESH_MS = 5000;

const folderName = (folder: Location): string =>
  decodeURIComponent(folder.uri.replace(/\/+$/u, '').split('/').pop() ?? '') || folder.uri;

export const LanShareDialog: FactoryComponent<LanShareDialogAttrs> = () => {
  let shown: LanShareRequest | undefined;
  let shares: readonly (SharedLink | LanShare)[] = [];
  let minutes: number = LAN_MINUTES[0];
  let receiving = false;
  let policy: LanReceive['policy'] = 'keepBoth';
  let message: string | undefined;
  let busy = false;
  let timer: ReturnType<typeof setInterval> | undefined;

  function refresh(attrs: LanShareDialogAttrs): void {
    if (shown === undefined) return;
    void attrs
      .list(shown.kind)
      .then((open) => {
        shares = open;
      })
      .catch((error: unknown) => {
        message = errorText(error);
      })
      .finally(() => m.redraw());
  }

  function run(attrs: LanShareDialogAttrs, work: () => Promise<unknown>): void {
    busy = true;
    message = undefined;
    void work()
      .catch((error: unknown) => {
        message = errorText(error);
      })
      .finally(() => {
        busy = false;
        refresh(attrs);
      });
  }

  function close(): void {
    if (timer !== undefined) clearInterval(timer);
    timer = undefined;
    shown = undefined;
  }

  /** One running share: what, where, until when, and a way to end it. */
  const shareView = (
    attrs: LanShareDialogAttrs,
    kind: LanShareRequest['kind'],
    share: SharedLink | LanShare,
  ): m.Children =>
    m('.fm-lan-share', { key: share.id }, [
      'qrSvg' in share
        ? m('img', {
            src: `data:image/svg+xml;utf8,${encodeURIComponent(share.qrSvg)}`,
            alt: t('lanShare', 'qrCode'),
            width: 240,
            height: 240,
          })
        : null,
      m('p', { style: 'word-break: break-all' }, m('code', share.url)),
      m('p', share.names.join(', ')),
      'receiveFolder' in share && share.receiveFolder
        ? m('p', t('lanShare', 'receiving', { folder: share.receiveFolder }))
        : null,
      m(
        'p',
        t('lanShare', 'until', {
          time:
            kind === 'server'
              ? formatDateTime(share.expiresAt)
              : new Date(share.expiresAt).toLocaleTimeString(),
        }),
      ),
      m(
        'button.btn-flat',
        { type: 'button', onclick: () => attrs.onCopy(share.url) },
        t('lanShare', 'copy'),
      ),
      m(
        'button.btn-flat',
        { type: 'button', onclick: () => run(attrs, () => attrs.stop(kind, share.id)) },
        t('lanShare', 'stop'),
      ),
    ]);

  return {
    onremove: close,
    view: ({ attrs }) => {
      if (attrs.request !== shown) {
        close();
        shown = attrs.request;
        shares = [];
        message = undefined;
        busy = false;
        receiving = false;
        minutes = shown?.kind === 'server' ? SERVER_MINUTES[0] : LAN_MINUTES[0];
        if (shown !== undefined) {
          refresh(attrs);
          timer = setInterval(() => refresh(attrs), REFRESH_MS);
        }
      }
      const request = attrs.request;
      const server = request?.kind === 'server';
      const nothing = (request?.sources.length ?? 0) === 0 && !receiving;
      return m(LazyModalPanel, {
        title: t('lanShare', server ? 'serverTitle' : 'title'),
        className: 'fm-dense-modal',
        description:
          request === undefined
            ? undefined
            : m('div', [
                m('p', t('lanShare', server ? 'serverWarning' : 'warning')),
                receiving ? m('p', t('lanShare', 'receiveWarning')) : null,
                m(Select<number>, {
                  label: t('lanShare', 'lasts'),
                  options: server
                    ? [
                        { id: SERVER_MINUTES[0], label: t('lanShare', 'hour') },
                        { id: SERVER_MINUTES[1], label: t('lanShare', 'day') },
                        { id: SERVER_MINUTES[2], label: t('lanShare', 'week') },
                      ]
                    : [
                        { id: LAN_MINUTES[0], label: t('lanShare', 'quarter') },
                        { id: LAN_MINUTES[1], label: t('lanShare', 'hour') },
                        { id: LAN_MINUTES[2], label: t('lanShare', 'hours') },
                      ],
                  checkedId: minutes,
                  onchange: (value: number[]) => {
                    minutes = value[0] ?? minutes;
                  },
                }),
                server || request.folder === undefined
                  ? null
                  : [
                      m(Switch, {
                        left: '',
                        right: t('lanShare', 'receive', { folder: folderName(request.folder) }),
                        checked: receiving,
                        onchange: (checked: boolean) => {
                          receiving = checked;
                        },
                      }),
                      receiving
                        ? m(Select<LanReceive['policy']>, {
                            label: t('lanTransfer', 'conflicts'),
                            options: [
                              { id: 'keepBoth', label: t('lanTransfer', 'keepBoth') },
                              { id: 'skip', label: t('lanTransfer', 'skip') },
                            ],
                            checkedId: policy,
                            onchange: (value: LanReceive['policy'][]) => {
                              policy = value[0] ?? policy;
                            },
                          })
                        : null,
                    ],
                message === undefined ? undefined : m('p.fm-error', { role: 'alert' }, message),
                shares.map((share) => shareView(attrs, request.kind, share)),
              ]),
        isOpen: request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onCancel();
        },
        buttons: [
          { label: t('button', 'close'), onclick: attrs.onCancel },
          {
            label: t('lanShare', 'start'),
            disabled: busy || nothing,
            onclick: () => {
              if (request === undefined) return;
              const receive =
                receiving && request.folder !== undefined
                  ? { folder: request.folder, policy }
                  : undefined;
              run(attrs, () => attrs.start(request, minutes, receive));
            },
          },
        ],
      });
    },
  };
};
