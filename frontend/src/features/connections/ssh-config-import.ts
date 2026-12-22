import m, { type FactoryComponent } from 'mithril';
import { FlatButton } from 'mithril-materialized';
import { tickBox } from '../../components/tick-box';
import { t } from '../../i18n';
import type { SshConfigImportResult, SshConfigPreview } from '../../models/connection';

/**
 * Imports the hosts of the backend machine's `~/.ssh/config` as saved SSH connections
 * (task 0505): a preview with a tick box per host, then one import. A host whose alias matches a
 * saved connection's name updates it (host, port, user, certificate, jump host) and leaves its
 * login and secret alone; others are created.
 */
export interface SshConfigImportAttrs {
  readonly onPreview: () => Promise<SshConfigPreview>;
  readonly onImport: (aliases: readonly string[]) => Promise<SshConfigImportResult>;
  /** Called after a successful import so the connection list reloads. */
  readonly onImported: (result: SshConfigImportResult) => void;
}

function errorText(cause: unknown, fallback: string): string {
  return cause instanceof Error ? cause.message : fallback;
}

type Phase =
  | { readonly kind: 'closed' }
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly preview: SshConfigPreview }
  | { readonly kind: 'importing'; readonly preview: SshConfigPreview };

export const SshConfigImport: FactoryComponent<SshConfigImportAttrs> = () => {
  let phase: Phase = { kind: 'closed' };
  let selected = new Set<string>();
  let error: string | undefined;
  let outcome: string | undefined;

  const open = (attrs: SshConfigImportAttrs): void => {
    phase = { kind: 'loading' };
    error = undefined;
    outcome = undefined;
    attrs.onPreview().then(
      (preview) => {
        selected = new Set(preview.hosts.map((host) => host.alias));
        phase = { kind: 'ready', preview };
        m.redraw();
      },
      (cause: unknown) => {
        phase = { kind: 'closed' };
        error = errorText(cause, t('connections', 'sshConfigPreviewFailed'));
        m.redraw();
      },
    );
  };

  const run = (attrs: SshConfigImportAttrs, preview: SshConfigPreview): void => {
    phase = { kind: 'importing', preview };
    error = undefined;
    attrs.onImport([...selected]).then(
      (result) => {
        phase = { kind: 'closed' };
        outcome = t('connections', 'sshConfigImported', {
          created: String(result.created),
          updated: String(result.updated),
        });
        attrs.onImported(result);
        m.redraw();
      },
      (cause: unknown) => {
        phase = { kind: 'ready', preview };
        error = errorText(cause, t('connections', 'sshConfigImportFailed'));
        m.redraw();
      },
    );
  };

  return {
    view: ({ attrs }) => {
      const status = [
        outcome === undefined ? undefined : m('.fm-field-success', outcome),
        error === undefined ? undefined : m('.fm-field-error', error),
      ];
      if (phase.kind === 'closed') {
        return m('.fm-ssh-config-import', [
          m(FlatButton, {
            className: 'fm-ssh-config-import-open',
            label: t('connections', 'sshConfigImport'),
            onclick: () => open(attrs),
          }),
          status,
        ]);
      }
      if (phase.kind === 'loading') {
        return m('.fm-ssh-config-import', m('p', t('connections', 'sshConfigLoading')));
      }
      const { preview } = phase;
      const importing = phase.kind === 'importing';
      return m('.fm-ssh-config-import', { role: 'group' }, [
        m('p.fm-ssh-config-source', t('connections', 'sshConfigSource', { path: preview.source })),
        !preview.found || preview.hosts.length === 0
          ? m('p', t('connections', preview.found ? 'sshConfigNoHosts' : 'sshConfigNotFound'))
          : m(
              'ul.fm-ssh-config-hosts',
              preview.hosts.map((host) =>
                m(
                  'li',
                  { key: host.alias },
                  tickBox({
                    checked: selected.has(host.alias),
                    disabled: importing,
                    onToggle: (checked) => {
                      if (checked) selected.add(host.alias);
                      else selected.delete(host.alias);
                    },
                    label: [
                      m('strong', host.alias),
                      ` ${host.user.length > 0 ? `${host.user}@` : ''}${host.host}:${host.port}`,
                      host.jump === undefined || host.jump === null
                        ? undefined
                        : ` ${t('connections', 'sshConfigVia', { jump: host.jump })}`,
                      host.existingConnectionId === undefined || host.existingConnectionId === null
                        ? undefined
                        : m('em', ` · ${t('connections', 'sshConfigUpdates')}`),
                      host.jumpUnresolved
                        ? m('em', ` · ${t('connections', 'sshConfigJumpUnknown')}`)
                        : undefined,
                    ],
                  }),
                ),
              ),
            ),
        status,
        m('.fm-ssh-config-actions', [
          m(FlatButton, {
            label: t('button', 'cancel'),
            disabled: importing,
            onclick: () => {
              phase = { kind: 'closed' };
              error = undefined;
            },
          }),
          m(FlatButton, {
            className: 'fm-ssh-config-run',
            label: t('connections', 'sshConfigRun', { count: String(selected.size) }),
            disabled: importing || selected.size === 0,
            onclick: () => run(attrs, preview),
          }),
        ]),
      ]);
    },
  };
};
