import m, { type FactoryComponent } from 'mithril';
import { Select } from 'mithril-materialized';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import type { LanShare, Location } from '../../models';

/** Puts the selected files on a short-lived web page, shown as a QR code (task 0539). */
export const LAN_SHARE_ACTION_ID = 'client.lanShare';

export interface LanShareRequest {
  readonly sources: readonly Location[];
}

export interface LanShareDialogAttrs {
  readonly request: LanShareRequest | undefined;
  readonly start: (sources: readonly Location[], minutes: number) => Promise<LanShare>;
  readonly list: () => Promise<LanShare[]>;
  readonly stop: (id: string) => Promise<void>;
  readonly onCancel: () => void;
}

const MINUTES = [15, 60, 480] as const;
const REFRESH_MS = 5000;

export const LanShareDialog: FactoryComponent<LanShareDialogAttrs> = () => {
  let shown: LanShareRequest | undefined;
  let shares: readonly LanShare[] = [];
  let minutes: number = MINUTES[0];
  let message: string | undefined;
  let busy = false;
  let timer: ReturnType<typeof setInterval> | undefined;

  function refresh(attrs: LanShareDialogAttrs): void {
    void attrs
      .list()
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
  const shareView = (attrs: LanShareDialogAttrs, share: LanShare): m.Children =>
    m('.fm-lan-share', { key: share.id }, [
      m('img', {
        src: `data:image/svg+xml;utf8,${encodeURIComponent(share.qrSvg)}`,
        alt: t('lanShare', 'qrCode'),
        width: 240,
        height: 240,
      }),
      m('p', { style: 'word-break: break-all' }, m('code', share.url)),
      m('p', share.names.join(', ')),
      m('p', t('lanShare', 'until', { time: new Date(share.expiresAt).toLocaleTimeString() })),
      m(
        'button.btn-flat',
        { type: 'button', onclick: () => run(attrs, () => attrs.stop(share.id)) },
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
        if (shown !== undefined) {
          refresh(attrs);
          timer = setInterval(() => refresh(attrs), REFRESH_MS);
        }
      }
      const request = attrs.request;
      return m(LazyModalPanel, {
        title: t('lanShare', 'title'),
        className: 'fm-dense-modal',
        description:
          request === undefined
            ? undefined
            : m('div', [
                m('p', t('lanShare', 'warning')),
                m(Select<number>, {
                  label: t('lanShare', 'lasts'),
                  options: [
                    { id: MINUTES[0], label: t('lanShare', 'quarter') },
                    { id: MINUTES[1], label: t('lanShare', 'hour') },
                    { id: MINUTES[2], label: t('lanShare', 'hours') },
                  ],
                  checkedId: minutes,
                  onchange: (value: number[]) => {
                    minutes = value[0] ?? minutes;
                  },
                }),
                message === undefined ? undefined : m('p.fm-error', { role: 'alert' }, message),
                shares.map((share) => shareView(attrs, share)),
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
            disabled: busy || (request?.sources.length ?? 0) === 0,
            onclick: () => {
              if (request !== undefined) run(attrs, () => attrs.start(request.sources, minutes));
            },
          },
        ],
      });
    },
  };
};
