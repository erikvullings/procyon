import m, { type FactoryComponent } from 'mithril';
import { Switch } from 'mithril-materialized';
import type { ConnectionClient } from '../../api/client/connection-client.ts';
import { t } from '../../i18n';
import type { ShellIntegration, ShellIntegrationStatus } from '../../models';

export interface ShellIntegrationSettingsAttrs {
  readonly client: ConnectionClient;
}

function labelOf(integration: ShellIntegration): string {
  switch (integration) {
    case 'commandLine':
      return t('settings', 'integrationCommandLine');
    case 'folderMenu':
      return t('settings', 'integrationFolderMenu');
    case 'defaultFolderHandler':
      return t('settings', 'integrationDefaultFolderHandler');
    case 'links':
      return t('settings', 'integrationLinks');
  }
}

/** Opt-in hooks into the operating system. They act at once: each one writes outside Procyon. */
export const ShellIntegrationSettings: FactoryComponent<ShellIntegrationSettingsAttrs> = () => {
  let statuses: readonly ShellIntegrationStatus[] = [];
  let busy = false;
  let error: string | undefined;

  async function apply(work: () => Promise<readonly ShellIntegrationStatus[]>): Promise<void> {
    busy = true;
    error = undefined;
    try {
      statuses = await work();
    } catch (cause) {
      error = cause instanceof Error ? cause.message : t('settings', 'integrationFailed');
    }
    busy = false;
    m.redraw();
  }

  return {
    oninit: ({ attrs }) => {
      void apply(() => attrs.client.getShellIntegrations());
    },
    view: ({ attrs }) => {
      if (statuses.length === 0 && error === undefined) return undefined;
      return m('.fm-shell-integration-settings', [
        m('h5', t('settings', 'integrationHeading')),
        statuses.map(({ integration, installed }) =>
          m(Switch, {
            key: integration,
            label: labelOf(integration),
            checked: installed,
            disabled: busy,
            left: t('settings', 'off'),
            right: t('settings', 'on'),
            onchange: (enabled: boolean) =>
              void apply(() => attrs.client.setShellIntegration(integration, enabled)),
          }),
        ),
        error === undefined ? undefined : m('.fm-update-error', { role: 'alert' }, error),
      ]);
    },
  };
};
