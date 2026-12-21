import m, { type FactoryComponent } from 'mithril';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import type { Location, PreviousVersionsResult } from '../../models';
import { type PreviousVersionsDialogRequest, showLocation } from './previous-versions-actions';

export interface PreviousVersionsDialogAttrs {
  readonly request: PreviousVersionsDialogRequest | undefined;
  readonly client: Pick<WorkspaceClient, 'previousVersions'>;
  /** Opens a folder in the active pane. */
  readonly onShow: (location: Location) => void;
  readonly onClose: () => void;
}

type Version = PreviousVersionsResult['versions'][number];

function formatBytes(bytes: number): string {
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(1)} ${units[unit]}`;
}

function formatTime(value: string | null | undefined): string {
  return value === undefined || value === null ? '' : new Date(value).toLocaleString();
}

/** "Previous versions…": the earlier copies of a file or folder, newest snapshot first. */
export const PreviousVersionsDialog: FactoryComponent<PreviousVersionsDialogAttrs> = () => {
  let abort: AbortController | undefined;
  let loadedKey = '';
  let result: PreviousVersionsResult | undefined;
  let failure: string | undefined;

  function load(attrs: PreviousVersionsDialogAttrs): void {
    const request = attrs.request;
    if (request === undefined) return;
    abort?.abort();
    abort = new AbortController();
    const { signal } = abort;
    result = undefined;
    failure = undefined;
    attrs.client
      .previousVersions({ location: request.location }, signal)
      .then((value) => {
        if (signal.aborted) return;
        result = value;
      })
      .catch((error: unknown) => {
        if (signal.aborted) return;
        failure = t('previousVersions', 'failed', { message: errorText(error) });
      })
      .finally(() => m.redraw());
  }

  function row(version: Version, attrs: PreviousVersionsDialogAttrs): m.Vnode {
    return m('tr', { key: `${version.source}:${version.snapshot}` }, [
      m('td', t('previousVersions', `source_${version.source}`)),
      m('td', version.snapshot),
      m('td', formatTime(version.snapshotTime)),
      m('td', formatTime(version.modified)),
      m('td.right-align', version.isDirectory ? '' : formatBytes(version.size)),
      m(
        'td',
        m(
          'button.btn-flat',
          { type: 'button', onclick: () => attrs.onShow(showLocation(version)) },
          t('previousVersions', 'show'),
        ),
      ),
    ]);
  }

  function body(attrs: PreviousVersionsDialogAttrs): m.Children {
    if (failure !== undefined) return m('p.fm-error', { role: 'alert' }, failure);
    if (result === undefined) return m('p', { role: 'status' }, t('previousVersions', 'loading'));
    if (result.versions.length === 0) {
      return m('p', { role: 'status' }, t('previousVersions', 'none'));
    }
    return m('table.fm-previous-versions', [
      m(
        'thead',
        m('tr', [
          m('th', t('previousVersions', 'source')),
          m('th', t('previousVersions', 'snapshot')),
          m('th', t('previousVersions', 'snapshotTime')),
          m('th', t('previousVersions', 'modified')),
          m('th.right-align', t('previousVersions', 'size')),
          m('th'),
        ]),
      ),
      m(
        'tbody',
        result.versions.map((version) => row(version, attrs)),
      ),
    ]);
  }

  return {
    onupdate: ({ attrs }) => {
      const key = attrs.request?.location.uri ?? '';
      if (attrs.request !== undefined && key !== loadedKey) {
        loadedKey = key;
        load(attrs);
      }
      if (attrs.request === undefined) {
        abort?.abort();
        result = undefined;
        failure = undefined;
        loadedKey = '';
      }
    },
    onremove: () => abort?.abort(),
    view: ({ attrs }) =>
      m(LazyModalPanel, {
        title: t('previousVersions', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined
            ? undefined
            : m('.fm-previous-versions', [m('p', attrs.request.name), body(attrs)]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        buttons: [{ label: t('button', 'close'), onclick: attrs.onClose }],
      }),
  };
};
