import m, { type FactoryComponent } from 'mithril';
import { FlatButton } from 'mithril-materialized';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { t } from '../../i18n';
import { formatBytes, formatNumber } from '../../i18n/format';
import type { Location } from '../../models/location';
import type { NameIndex, NameIndexFolder } from '../../models/name-index';

interface Attrs {
  client: FileManagerClient;
  paneFolders: { left?: Location; right?: Location };
}

/** While a folder is being read, how often to ask how far it is. */
const POLL_MS = 1500;

function path(location: Location): string {
  try {
    return decodeURIComponent(new URL(location.uri).pathname);
  } catch {
    return location.uri;
  }
}

/** Procyon's own file name index: off until a folder is chosen (task 0564). */
export const NameIndexSettings: FactoryComponent<Attrs> = () => {
  let index: NameIndex | undefined;
  let excluded = '';
  let busy = false;
  let error: string | undefined;
  let alive = true;
  let timer: number | undefined;

  async function run(request: () => Promise<NameIndex>): Promise<void> {
    busy = true;
    error = undefined;
    try {
      const next = await request();
      if (index === undefined) excluded = next.excluded.join(', ');
      index = next;
    } catch (failure) {
      error = failure instanceof Error ? failure.message : String(failure);
    } finally {
      busy = false;
      if (alive) m.redraw();
    }
  }

  function choose(client: FileManagerClient, folders: readonly Location[]): void {
    const names = excluded
      .split(',')
      .map((name) => name.trim())
      .filter((name) => name !== '');
    void run(() => client.configureNameIndex({ folders, excluded: names }));
  }

  function status(folder: NameIndexFolder): string {
    if (folder.state === 'failed') return folder.problem ?? t('nameIndex', 'failed');
    if (folder.state === 'building') return t('nameIndex', 'building');
    return t('nameIndex', 'ready', {
      entries: formatNumber(folder.entries),
      size: formatBytes(folder.bytes),
    });
  }

  return {
    oninit({ attrs }) {
      void run(() => attrs.client.getNameIndex());
    },
    oncreate({ attrs }) {
      timer = window.setInterval(() => {
        if (!busy && index?.folders.some((folder) => folder.state === 'building')) {
          void run(() => attrs.client.getNameIndex());
        }
      }, POLL_MS);
    },
    onremove() {
      alive = false;
      window.clearInterval(timer);
    },
    view({ attrs: { client, paneFolders } }) {
      const folders = index?.folders ?? [];
      const chosen = folders.map((folder) => folder.location);
      const offered = [paneFolders.left, paneFolders.right].filter(
        (location, at, all): location is Location =>
          index !== undefined &&
          location?.providerId === 'file' &&
          all.findIndex((other) => other?.uri === location.uri) === at &&
          !chosen.some((folder) => folder.uri === location.uri),
      );
      return m('section.fm-name-index', [
        m('h4.fm-settings-section-heading', t('nameIndex', 'title')),
        m('p', t('nameIndex', 'intro')),
        error === undefined ? undefined : m('p.fm-field-error', { role: 'alert' }, error),
        folders.length === 0
          ? m('p', t('nameIndex', 'off'))
          : m(
              'ul',
              folders.map((folder) =>
                m('li', { key: folder.location.uri }, [
                  m('strong', path(folder.location)),
                  m('span', ` — ${status(folder)}`),
                  m(FlatButton, {
                    label: t('nameIndex', 'remove'),
                    disabled: busy,
                    onclick: () =>
                      choose(
                        client,
                        chosen.filter((other) => other.uri !== folder.location.uri),
                      ),
                  }),
                ]),
              ),
            ),
        m(
          '.fm-name-index-add',
          offered.map((location) =>
            m(FlatButton, {
              label: t('nameIndex', 'add', { folder: path(location) }),
              disabled: busy,
              onclick: () => choose(client, [...chosen, location]),
            }),
          ),
        ),
        m('label.fm-name-index-excluded', [
          t('nameIndex', 'excluded'),
          m('input', {
            type: 'text',
            value: excluded,
            oninput: (event: InputEvent) => {
              excluded = (event.target as HTMLInputElement).value;
            },
            onchange: () => {
              if (chosen.length > 0) choose(client, chosen);
            },
          }),
        ]),
        m('p', t('nameIndex', 'alwaysExcluded', { names: index?.alwaysExcluded.join(', ') ?? '' })),
        folders.length === 0
          ? undefined
          : m(FlatButton, {
              label: t('nameIndex', 'turnOff'),
              disabled: busy,
              onclick: () => choose(client, []),
            }),
      ]);
    },
  };
};
