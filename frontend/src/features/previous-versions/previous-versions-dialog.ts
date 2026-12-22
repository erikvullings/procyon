import m, { type FactoryComponent } from 'mithril';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import { formatBytes, formatDateTime } from '../../i18n/format';
import type { Location, PreviousVersionsResult } from '../../models';
import { type PreviousVersionsDialogRequest, showLocation } from './previous-versions-actions';

export interface PreviousVersionsDialogAttrs {
  readonly request: PreviousVersionsDialogRequest | undefined;
  readonly client: Pick<
    WorkspaceClient,
    'previousVersions' | 'restorePreviousVersion' | 'savePreviousVersionCopy'
  >;
  /** Opens a folder in the active pane. */
  readonly onShow: (location: Location) => void;
  /** A cloud version was restored or saved as a copy, so the folder listing is out of date. */
  readonly onChanged: () => void;
  readonly onClose: () => void;
}

type Version = PreviousVersionsResult['versions'][number];

function formatTime(value: string | null | undefined): string {
  return value === undefined || value === null ? '' : formatDateTime(value);
}

/** "Previous versions…": the earlier copies of a file or folder, newest snapshot first. */
export const PreviousVersionsDialog: FactoryComponent<PreviousVersionsDialogAttrs> = () => {
  let abort: AbortController | undefined;
  let loadedKey = '';
  let result: PreviousVersionsResult | undefined;
  let failure: string | undefined;
  /** The cloud version being restored or saved, so its buttons wait. */
  let busyVersion: string | undefined;
  let outcome: string | undefined;

  function act(
    attrs: PreviousVersionsDialogAttrs,
    version: Version,
    run: (target: { location: Location; versionId: string }) => Promise<string>,
  ): void {
    const request = attrs.request;
    if (request === undefined || version.versionId === undefined || version.versionId === null) {
      return;
    }
    busyVersion = version.versionId;
    outcome = undefined;
    failure = undefined;
    run({ location: request.location, versionId: version.versionId })
      .then((message) => {
        outcome = message;
        attrs.onChanged();
        load(attrs);
      })
      .catch((error: unknown) => {
        failure = t('previousVersions', 'failed', { message: errorText(error) });
      })
      .finally(() => {
        busyVersion = undefined;
        m.redraw();
      });
  }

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

  function cloudActions(version: Version, attrs: PreviousVersionsDialogAttrs): m.Children {
    if (version.current === true) return m('em', t('previousVersions', 'current'));
    const busy = busyVersion !== undefined;
    return [
      m(
        'button.btn-flat',
        {
          type: 'button',
          disabled: busy,
          onclick: () =>
            act(attrs, version, async (target) => {
              await attrs.client.restorePreviousVersion(target);
              return t('previousVersions', 'restored');
            }),
        },
        t('previousVersions', 'restore'),
      ),
      m(
        'button.btn-flat',
        {
          type: 'button',
          disabled: busy,
          onclick: () =>
            act(attrs, version, async (target) => {
              const saved = await attrs.client.savePreviousVersionCopy(target);
              return t('previousVersions', 'savedCopy', {
                name: decodeURIComponent(saved.location.uri.split('/').pop() ?? ''),
              });
            }),
        },
        t('previousVersions', 'saveCopy'),
      ),
    ];
  }

  function row(version: Version, attrs: PreviousVersionsDialogAttrs): m.Vnode {
    const cloud = version.source === 'cloud';
    return m('tr', { key: `${version.source}:${version.snapshot}` }, [
      m('td', t('previousVersions', `source_${version.source}`)),
      m('td', cloud ? (version.modifiedBy ?? version.snapshot) : version.snapshot),
      m('td', formatTime(version.snapshotTime)),
      m('td', formatTime(version.modified)),
      m('td.right-align', version.isDirectory ? '' : formatBytes(version.size)),
      m(
        'td',
        cloud
          ? cloudActions(version, attrs)
          : m(
              'button.btn-flat',
              { type: 'button', onclick: () => attrs.onShow(showLocation(version)) },
              t('previousVersions', 'show'),
            ),
      ),
    ]);
  }

  function body(attrs: PreviousVersionsDialogAttrs): m.Children {
    if (failure !== undefined) return m('p.fm-error', { role: 'alert' }, failure);
    const message = outcome === undefined ? undefined : m('p', { role: 'status' }, outcome);
    if (result === undefined) return m('p', { role: 'status' }, t('previousVersions', 'loading'));
    if (result.versions.length === 0) {
      return m('p', { role: 'status' }, t('previousVersions', 'none'));
    }
    return [
      message,
      m('table.fm-previous-versions', [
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
      ]),
    ];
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
        outcome = undefined;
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
