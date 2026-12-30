import m, { type FactoryComponent } from 'mithril';
import { FlatButton, Switch } from 'mithril-materialized';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { DEFAULT_MCP_CALL_TIMEOUT_SECONDS } from '../../api/client/settings-mapping';
import { t } from '../../i18n';
import type { McpSecretSetting, McpServerSettings, McpServerStatus } from '../../models';

export interface McpServersEditorAttrs {
  readonly client: FileManagerClient;
  readonly servers: readonly McpServerSettings[];
  readonly onChange: (servers: readonly McpServerSettings[]) => void;
  /**
   * Told of each secret stored for a server that is not saved yet. The settings dialog discards
   * what is still unused when it is cancelled or closed.
   */
  readonly onSecretStored?: ((secret: string) => void) | undefined;
  /** Tools above which the assistants search them instead of seeing them all; 0 lists all. */
  readonly toolSearchThreshold: number;
  readonly onToolSearchThresholdChange: (threshold: number) => void;
}

/** A server name is the start of its tools' names (task 0370). */
const NAME_PATTERN = /^[A-Za-z0-9_-]{1,32}$/u;
/** How often the state of the servers is read while the editor is open. */
const STATUS_POLL_MS = 3000;

interface SecretRow {
  name: string;
  value: string;
}

/** The form for a server that is not added yet. */
interface Draft {
  name: string;
  kind: 'stdio' | 'http';
  command: string;
  args: string;
  url: string;
  timeout: string;
  secrets: SecretRow[];
}

const emptyDraft = (): Draft => ({
  name: '',
  kind: 'stdio',
  command: '',
  args: '',
  url: '',
  timeout: String(DEFAULT_MCP_CALL_TIMEOUT_SECONDS),
  secrets: [],
});

/** Shortest and longest timeout the backend accepts, in seconds. */
const MIN_TIMEOUT = 5;
const MAX_TIMEOUT = 1800;
const DEFAULT_TOOL_SEARCH_THRESHOLD = 40;
const MAX_TOOL_SEARCH_THRESHOLD = 1000;

/** What the person typed as seconds, brought into the accepted range. */
function timeoutSeconds(text: string): number {
  const seconds = Math.round(Number(text));
  if (!Number.isFinite(seconds)) return DEFAULT_MCP_CALL_TIMEOUT_SECONDS;
  return Math.min(MAX_TIMEOUT, Math.max(MIN_TIMEOUT, seconds));
}

/** The credential references a server holds. */
function secretsOf(server: McpServerSettings): string[] {
  const entries =
    server.transport.kind === 'stdio' ? server.transport.env : server.transport.headers;
  return entries.map((entry) => entry.secret);
}

/** What the person sees of how a server is reached: never a secret, only names. */
export function transportSummary(server: McpServerSettings): string {
  const { transport } = server;
  return transport.kind === 'stdio'
    ? [transport.command, ...transport.args].join(' ')
    : transport.url;
}

function stateText(status: McpServerStatus | undefined, server: McpServerSettings): string {
  if (!server.enabled) return t('mcpServers', 'stateDisabled');
  switch (status?.state) {
    case 'connected':
      return t('mcpServers', 'stateConnected', { count: String(status.tools) });
    case 'reconnecting':
      return t('mcpServers', 'stateReconnecting');
    case 'unavailable':
      return status.detail === undefined
        ? t('mcpServers', 'stateUnavailable')
        : `${t('mcpServers', 'stateUnavailable')}: ${status.detail}`;
    case 'stopped':
      return t('mcpServers', 'stateStopped');
    default:
      // Saved settings start or stop servers; an unsaved switch has no state yet.
      return t('mcpServers', 'stateConnecting');
  }
}

/** The threshold typed, within what the backend keeps; anything that is not a number is the default. */
function toolSearchThresholdOf(typed: string): number {
  const value = typed.trim() === '' ? Number.NaN : Number(typed);
  if (!Number.isFinite(value)) return DEFAULT_TOOL_SEARCH_THRESHOLD;
  return Math.min(MAX_TOOL_SEARCH_THRESHOLD, Math.max(0, Math.round(value)));
}

/**
 * Lists the MCP servers of the agent and adds new ones. Secret values (environment values, HTTP
 * headers) are stored in the credential store as they are added; the settings keep only the
 * references. Servers start or stop when the settings are saved.
 */
export const McpServersEditor: FactoryComponent<McpServersEditorAttrs> = () => {
  let draft: Draft = emptyDraft();
  let adding = false;
  let error: string | undefined;
  let statuses = new Map<string, McpServerStatus>();
  let timer: ReturnType<typeof setInterval> | undefined;

  const refresh = async (client: FileManagerClient): Promise<void> => {
    try {
      const list = await client.mcpServerStatus();
      statuses = new Map(list.map((status) => [status.name, status]));
      m.redraw();
    } catch {
      // The state is informational; the list still works without it.
    }
  };

  const add = async (attrs: McpServersEditorAttrs): Promise<void> => {
    const name = draft.name.trim();
    const taken = attrs.servers.some((server) => server.name.toLowerCase() === name.toLowerCase());
    if (!NAME_PATTERN.test(name) || taken) {
      error = t('mcpServers', 'invalidName');
      return;
    }
    const target = draft.kind === 'stdio' ? draft.command.trim() : draft.url.trim();
    if (target === '') {
      error = t('mcpServers', 'incomplete');
      return;
    }
    adding = true;
    error = undefined;
    m.redraw();
    const secrets: McpSecretSetting[] = [];
    try {
      for (const row of draft.secrets.filter((row) => row.name.trim() !== '' && row.value !== '')) {
        const secret = await attrs.client.storeMcpSecret(
          `MCP ${name}: ${row.name.trim()}`,
          row.value,
        );
        secrets.push({ name: row.name.trim(), secret });
        attrs.onSecretStored?.(secret);
      }
      const server: McpServerSettings =
        draft.kind === 'stdio'
          ? {
              name,
              transport: {
                kind: 'stdio',
                command: target,
                args: draft.args.split('\n').filter((line) => line.trim() !== ''),
                env: secrets,
              },
              enabled: false,
              trusted: false,
              callTimeoutSeconds: timeoutSeconds(draft.timeout),
            }
          : {
              name,
              transport: { kind: 'http', url: target, headers: secrets },
              enabled: false,
              trusted: false,
              callTimeoutSeconds: timeoutSeconds(draft.timeout),
            };
      attrs.onChange([...attrs.servers, server]);
      draft = emptyDraft();
    } catch {
      // A server that could not be added leaves none of its secrets behind.
      await Promise.all(
        secrets.map((stored) => attrs.client.discardMcpSecret(stored.secret).catch(() => false)),
      );
      error = t('mcpServers', 'storeFailed');
    } finally {
      adding = false;
      m.redraw();
    }
  };

  const field = (
    label: string,
    value: string,
    set: (value: string) => void,
    type = 'text',
  ): m.Children =>
    m('label.fm-mcp-field', [
      m('span', label),
      m(`input[type=${type}]`, {
        value,
        autocomplete: 'off',
        spellcheck: false,
        oninput: (event: InputEvent) => set((event.currentTarget as HTMLInputElement).value),
      }),
    ]);

  const secretRows = (rows: SecretRow[], addLabel: string): m.Children => [
    ...rows.map((row) =>
      m('.fm-mcp-secret', [
        field(t('mcpServers', 'secretName'), row.name, (value) => {
          row.name = value;
        }),
        field(
          t('mcpServers', 'secretValue'),
          row.value,
          (value) => {
            row.value = value;
          },
          'password',
        ),
        m(FlatButton, {
          label: t('mcpServers', 'remove'),
          onclick: () => {
            draft.secrets = draft.secrets.filter((other) => other !== row);
          },
        }),
      ]),
    ),
    m(FlatButton, {
      label: addLabel,
      onclick: () => {
        draft.secrets = [...draft.secrets, { name: '', value: '' }];
      },
    }),
  ];

  return {
    oncreate: ({ attrs }) => {
      void refresh(attrs.client);
      timer = setInterval(() => void refresh(attrs.client), STATUS_POLL_MS);
    },
    onremove: () => {
      if (timer !== undefined) clearInterval(timer);
    },
    view: ({ attrs }) => {
      const replace = (name: string, patch: Partial<McpServerSettings>): void => {
        attrs.onChange(
          attrs.servers.map((server) => (server.name === name ? { ...server, ...patch } : server)),
        );
      };
      return m('.fm-mcp-servers', [
        m('h6', t('mcpServers', 'title')),
        m('p.helper-text', t('mcpServers', 'hint')),
        attrs.servers.length === 0
          ? m('p.fm-mcp-empty', t('mcpServers', 'empty'))
          : m(
              'ul.fm-mcp-list',
              attrs.servers.map((server) =>
                m('li.fm-mcp-server', { key: server.name }, [
                  m('.fm-mcp-server-head', [
                    m('strong', server.name),
                    m('code.fm-mcp-summary', transportSummary(server)),
                    m('span.fm-mcp-state', stateText(statuses.get(server.name), server)),
                  ]),
                  m('.fm-mcp-server-controls', [
                    m(Switch, {
                      label: t('mcpServers', 'enabled'),
                      checked: server.enabled,
                      left: t('settings', 'off'),
                      right: t('settings', 'on'),
                      onchange: (enabled: boolean) => replace(server.name, { enabled }),
                    }),
                    m(
                      '.fm-mcp-trust',
                      { title: t('mcpServers', 'trustedHint') },
                      m(Switch, {
                        label: t('mcpServers', 'trusted'),
                        checked: server.trusted,
                        left: t('settings', 'off'),
                        right: t('settings', 'on'),
                        onchange: (trusted: boolean) => replace(server.name, { trusted }),
                      }),
                    ),
                    m('label.fm-mcp-timeout', { title: t('mcpServers', 'callTimeoutHint') }, [
                      m('span', t('mcpServers', 'callTimeout')),
                      m('input[type=number]', {
                        min: MIN_TIMEOUT,
                        max: MAX_TIMEOUT,
                        value: server.callTimeoutSeconds,
                        onchange: (event: Event) =>
                          replace(server.name, {
                            callTimeoutSeconds: timeoutSeconds(
                              (event.currentTarget as HTMLInputElement).value,
                            ),
                          }),
                      }),
                    ]),
                    m(FlatButton, {
                      label: t('mcpServers', 'remove'),
                      onclick: () => {
                        attrs.onChange(attrs.servers.filter((other) => other.name !== server.name));
                        // A server added in this dialog and removed again leaves no secret behind.
                        // One that is saved keeps its secrets until the removal is saved.
                        for (const reference of secretsOf(server)) {
                          void attrs.client.discardMcpSecret(reference).catch(() => false);
                        }
                      },
                    }),
                  ]),
                ]),
              ),
            ),
        m('form.fm-mcp-add', { onsubmit: (event: Event) => event.preventDefault() }, [
          field(t('mcpServers', 'name'), draft.name, (value) => {
            draft.name = value;
          }),
          m('label.fm-mcp-field', [
            m('span', t('mcpServers', 'kind')),
            m(
              'select.browser-default',
              {
                value: draft.kind,
                onchange: (event: Event) => {
                  draft.kind = (event.currentTarget as HTMLSelectElement).value as Draft['kind'];
                },
              },
              [
                m('option', { value: 'stdio' }, t('mcpServers', 'kindStdio')),
                m('option', { value: 'http' }, t('mcpServers', 'kindHttp')),
              ],
            ),
          ]),
          draft.kind === 'stdio'
            ? [
                field(t('mcpServers', 'command'), draft.command, (value) => {
                  draft.command = value;
                }),
                m('label.fm-mcp-field', [
                  m('span', t('mcpServers', 'args')),
                  m('textarea.browser-default', {
                    rows: 3,
                    spellcheck: false,
                    value: draft.args,
                    oninput: (event: InputEvent) => {
                      draft.args = (event.currentTarget as HTMLTextAreaElement).value;
                    },
                  }),
                ]),
                secretRows(draft.secrets, t('mcpServers', 'addEnv')),
              ]
            : [
                field(t('mcpServers', 'url'), draft.url, (value) => {
                  draft.url = value;
                }),
                secretRows(draft.secrets, t('mcpServers', 'addHeader')),
              ],
          field(
            `${t('mcpServers', 'callTimeout')}`,
            draft.timeout,
            (value) => {
              draft.timeout = value;
            },
            'number',
          ),
          error === undefined ? undefined : m('p.fm-mcp-error', { role: 'alert' }, error),
          m(FlatButton, {
            label: t('mcpServers', 'add'),
            disabled: adding,
            onclick: () => void add(attrs),
          }),
        ]),
        m('p.helper-text', t('mcpServers', 'saveNote')),
        m('label.fm-mcp-timeout.fm-mcp-tool-search', [
          m('span', t('mcpServers', 'toolSearchThreshold')),
          m('input[type=number]', {
            min: 0,
            max: MAX_TOOL_SEARCH_THRESHOLD,
            value: attrs.toolSearchThreshold,
            onchange: (event: Event) => {
              const input = event.currentTarget as HTMLInputElement;
              const threshold = toolSearchThresholdOf(input.value);
              // Also when the value is unchanged, so the field never keeps what was not kept.
              input.value = String(threshold);
              attrs.onToolSearchThresholdChange(threshold);
            },
          }),
        ]),
        m('p.helper-text', t('mcpServers', 'toolSearchThresholdHint')),
      ]);
    },
  };
};
