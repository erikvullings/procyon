import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import { formatBytes } from '../../i18n/format';
import type { LanConflictPolicy, LanPeer, LanStatus, Location } from '../../models';

export interface LanTransferRequest {
  /** Where accepted files go. */
  readonly folder: Location;
  /** What "Send" sends. */
  readonly sources: readonly Location[];
}

export interface LanTransferDialogAttrs {
  readonly request: LanTransferRequest | undefined;
  readonly status: () => Promise<LanStatus>;
  readonly configure: (enabled: boolean, deviceName: string) => Promise<void>;
  readonly openPairing: () => Promise<string>;
  readonly closePairing: () => Promise<void>;
  readonly pair: (device: string, code: string) => Promise<void>;
  readonly updatePeer: (device: string, name: string, folder?: Location) => Promise<void>;
  readonly removePeer: (device: string) => Promise<void>;
  readonly send: (device: string, sources: readonly Location[]) => Promise<unknown>;
  readonly accept: (offer: string, folder: Location, policy: LanConflictPolicy) => Promise<unknown>;
  readonly decline: (offer: string) => Promise<void>;
  readonly onCancel: () => void;
}

const REFRESH_MS = 2000;
/** How long the other side accepts a code (docs/lan-transfer-protocol.md). */
const CODE_LASTS_MS = 120_000;
const POLICIES: readonly LanConflictPolicy[] = ['keepBoth', 'replace', 'skip'];

/** The folder as the person knows it. */
const folderText = (folder: Location): string =>
  decodeURIComponent(folder.uri.replace(/^file:\/\//u, ''));

export const LanTransferDialog: FactoryComponent<LanTransferDialogAttrs> = () => {
  let shown: LanTransferRequest | undefined;
  let status: LanStatus | undefined;
  let deviceName = '';
  let code: string | undefined;
  let codeShown = { at: 0, peers: 0 };
  let names: Partial<Record<string, string>> = {};
  let codes: Partial<Record<string, string>> = {};
  let policy: LanConflictPolicy = 'keepBoth';
  let message: string | undefined;
  let busy = false;
  let timer: ReturnType<typeof setInterval> | undefined;

  function refresh(attrs: LanTransferDialogAttrs): void {
    const request = shown;
    void attrs
      .status()
      .then((result) => {
        if (shown !== request) return;
        // The name being typed is not overwritten by a refresh.
        if (status === undefined) deviceName = result.deviceName;
        status = result;
        // A code is good for one computer and two minutes; do not keep offering a dead one.
        if (
          code !== undefined &&
          (result.peers.length > codeShown.peers || Date.now() - codeShown.at >= CODE_LASTS_MS)
        ) {
          code = undefined;
        }
      })
      .catch((error: unknown) => {
        if (shown === request) message = errorText(error);
      })
      .finally(() => m.redraw());
  }

  function run(attrs: LanTransferDialogAttrs, work: () => Promise<unknown>): void {
    const request = shown;
    busy = true;
    message = undefined;
    void work()
      .catch((error: unknown) => {
        if (shown === request) message = errorText(error);
      })
      .finally(() => {
        if (shown !== request) return;
        busy = false;
        refresh(attrs);
        m.redraw();
      });
  }

  function stop(): void {
    if (timer !== undefined) clearInterval(timer);
    timer = undefined;
  }

  function open(attrs: LanTransferDialogAttrs): void {
    stop();
    if (code !== undefined) void attrs.closePairing();
    shown = attrs.request;
    status = undefined;
    code = undefined;
    codes = {};
    names = {};
    message = undefined;
    busy = false;
    if (shown === undefined) return;
    refresh(attrs);
    timer = setInterval(() => refresh(attrs), REFRESH_MS);
  }

  const button = (label: string, onclick: () => void, disabled = false): m.Children =>
    m('button.btn-flat', { type: 'button', disabled: busy || disabled, onclick }, label);

  function switchRow(attrs: LanTransferDialogAttrs, current: LanStatus): m.Children {
    const name = deviceName.trim();
    return [
      current.enabled ? null : m('p.fm-geo-hint', t('lanTransfer', 'exposure')),
      m('.fm-settings-backup-row', [
        m('input.browser-default', {
          type: 'text',
          'aria-label': t('lanTransfer', 'deviceName'),
          value: deviceName,
          maxlength: 64,
          oninput: (event: Event) => {
            deviceName = (event.currentTarget as HTMLInputElement).value;
          },
        }),
        current.enabled && name !== current.deviceName
          ? button(t('lanTransfer', 'rename'), () => run(attrs, () => attrs.configure(true, name)))
          : null,
        button(
          t('lanTransfer', current.enabled ? 'switchOff' : 'switchOn'),
          () => run(attrs, () => attrs.configure(!current.enabled, name)),
          name === '',
        ),
      ]),
    ];
  }

  function offers(attrs: LanTransferDialogAttrs, current: LanStatus): m.Children {
    if (current.offers.length === 0) return null;
    return [
      m('h6', t('lanTransfer', 'offers')),
      shown === undefined
        ? null
        : m('p', t('lanTransfer', 'saveTo', { folder: folderText(shown.folder) })),
      m('label', [
        t('lanTransfer', 'conflicts'),
        m(
          'select.browser-default',
          {
            value: policy,
            onchange: (event: Event) => {
              policy = (event.currentTarget as HTMLSelectElement).value as LanConflictPolicy;
            },
          },
          POLICIES.map((value) => m('option', { value }, t('lanTransfer', value))),
        ),
      ]),
      current.offers.map((offer) =>
        m('.fm-settings-backup-row', { key: offer.id }, [
          m(
            'span',
            t('lanTransfer', 'offer', {
              name: offer.name,
              items: offer.items.slice(0, 3).join(', '),
              files: offer.files,
              size: formatBytes(offer.bytes),
            }),
          ),
          button(t('lanTransfer', 'accept'), () => {
            const folder = shown?.folder;
            if (folder !== undefined) run(attrs, () => attrs.accept(offer.id, folder, policy));
          }),
          button(t('lanTransfer', 'decline'), () => run(attrs, () => attrs.decline(offer.id))),
        ]),
      ),
    ];
  }

  function peerRow(attrs: LanTransferDialogAttrs, peer: LanPeer): m.Children {
    const trusted = peer.autoAcceptFolder !== undefined && peer.autoAcceptFolder !== null;
    const sources = shown?.sources ?? [];
    const name = (names[peer.id] ?? peer.name).trim();
    return m('.fm-settings-backup-row', { key: peer.id }, [
      m('input.browser-default', {
        type: 'text',
        'aria-label': peer.name,
        value: names[peer.id] ?? peer.name,
        maxlength: 64,
        oninput: (event: Event) => {
          names[peer.id] = (event.currentTarget as HTMLInputElement).value;
        },
      }),
      name === peer.name || name === ''
        ? null
        : button(t('lanTransfer', 'rename'), () =>
            run(attrs, () => attrs.updatePeer(peer.id, name, peer.autoAcceptFolder ?? undefined)),
          ),
      m('span', t('lanTransfer', peer.online ? 'online' : 'offline')),
      sources.length === 0
        ? null
        : button(
            t('lanTransfer', 'send', { count: sources.length }),
            () => run(attrs, () => attrs.send(peer.id, sources)),
            !peer.online,
          ),
      button(t('lanTransfer', trusted ? 'askAgain' : 'alwaysAccept'), () =>
        run(attrs, () => attrs.updatePeer(peer.id, peer.name, trusted ? undefined : shown?.folder)),
      ),
      button(t('lanTransfer', 'forget'), () => run(attrs, () => attrs.removePeer(peer.id))),
    ]);
  }

  function devices(attrs: LanTransferDialogAttrs, current: LanStatus): m.Children {
    return [
      m('h6', t('lanTransfer', 'paired')),
      current.peers.length === 0 ? m('p.fm-geo-hint', t('lanTransfer', 'noPeers')) : null,
      current.peers.map((peer) => peerRow(attrs, peer)),
      m('h6', t('lanTransfer', 'nearby')),
      current.devices.length === 0 ? m('p.fm-geo-hint', t('lanTransfer', 'noDevices')) : null,
      current.devices.map((device) =>
        m('.fm-settings-backup-row', { key: device.id }, [
          m('span', device.name),
          m('input.browser-default', {
            type: 'text',
            inputmode: 'numeric',
            maxlength: 6,
            placeholder: t('lanTransfer', 'code'),
            value: codes[device.id] ?? '',
            oninput: (event: Event) => {
              codes[device.id] = (event.currentTarget as HTMLInputElement).value;
            },
          }),
          button(
            t('lanTransfer', 'pair'),
            () => run(attrs, () => attrs.pair(device.id, codes[device.id] ?? '')),
            (codes[device.id] ?? '').trim().length !== 6,
          ),
        ]),
      ),
      m('.fm-settings-backup-row', [
        m('span', code === undefined ? '' : t('lanTransfer', 'typeThis', { code })),
        button(t('lanTransfer', 'showCode'), () =>
          run(attrs, async () => {
            code = await attrs.openPairing();
            codeShown = { at: Date.now(), peers: current.peers.length };
          }),
        ),
      ]),
    ];
  }

  return {
    oninit: ({ attrs }) => open(attrs),
    onbeforeupdate: ({ attrs }) => {
      if (attrs.request !== shown) open(attrs);
    },
    onremove: stop,
    view: ({ attrs }) =>
      m(LazyModalPanel, {
        title: t('lanTransfer', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined || status === undefined
            ? undefined
            : m('.fm-lan-transfer', [
                switchRow(attrs, status),
                status.enabled ? [offers(attrs, status), devices(attrs, status)] : null,
                message === undefined ? null : m('p.fm-geo-hint', { role: 'alert' }, message),
              ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (isOpen: boolean) => {
          if (!isOpen) attrs.onCancel();
        },
        buttons: [{ label: t('button', 'close'), onclick: attrs.onCancel }],
      }),
  };
};
