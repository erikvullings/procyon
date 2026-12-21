/** Diagnostics view component (spec §30). */

import type { FactoryComponent, Vnode } from 'mithril';
import m from 'mithril';
import { toast } from 'mithril-materialized';
import type { ConnectionClient } from '../../api/client/connection-client.ts';
import type { WindowHostClient } from '../../api/client/window-host-client.ts';
import { t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import { writeSystemClipboardText } from '../clipboard/copy-selection-actions';
import type { DiagnosticsView } from './diagnostics';
import { diagnosticsFromDto } from './diagnostics';

interface DiagnosticsViewAttrs {
  readonly client: ConnectionClient;
  /** The host window, for the developer console. */
  readonly windowHost: Pick<WindowHostClient, 'openDevtools'>;
  /** Whether this install also checks for beta releases (Settings → Updates). */
  readonly betaUpdates?: boolean;
}

interface DiagnosticsState {
  diagnostics: DiagnosticsView | null;
  loading: boolean;
  error: string | null;
}

/** Diagnostics view component for troubleshooting and bug reports. Goes through the
 * runtime-selected {@link ConnectionClient} (Tauri IPC on desktop, HTTP elsewhere) rather than a
 * raw `fetch`, so it works when there's no separately-running `fm-server` to proxy to. */
export const DiagnosticsViewComponent: FactoryComponent<DiagnosticsViewAttrs> = ({ attrs }) => {
  const { client } = attrs;
  const state: DiagnosticsState = {
    diagnostics: null,
    loading: true,
    error: null,
  };

  const loadDiagnostics = async () => {
    state.loading = true;
    state.error = null;
    try {
      const dto = await client.getDiagnostics();
      state.diagnostics = diagnosticsFromDto(dto);
    } catch (err) {
      state.error = err instanceof Error ? err.message : t('diagnostics', 'unknown');
    } finally {
      state.loading = false;
      m.redraw();
    }
  };

  return {
    oncreate: () => {
      void loadDiagnostics();
    },
    view: ({ attrs: current }): Vnode => {
      if (state.loading) {
        return m('div.diagnostics-view', m('p', t('diagnostics', 'loading')));
      }

      if (state.error !== null) {
        return m('div.diagnostics-view.error', [
          m('h2', t('diagnostics', 'errorTitle')),
          m('p', t('diagnostics', 'failedToLoad', { error: state.error })),
          m('button', { onclick: () => void loadDiagnostics() }, t('diagnostics', 'retry')),
        ]);
      }

      if (state.diagnostics === null) {
        return m('div.diagnostics-view', m('p', t('diagnostics', 'noDiagnostics')));
      }

      const diag = state.diagnostics;

      return m('div.diagnostics-view', [
        m('p.diagnostics-subtitle', [
          m(
            'button.copy-btn',
            {
              onclick: () => void copyDiagnosticsToClipboard(diag, current.betaUpdates === true),
              title: t('diagnostics', 'copyTitle'),
            },
            t('diagnostics', 'copyForBugReport'),
          ),
          diag.runtimeCapabilities.runtime === 'tauri'
            ? m(
                'button.copy-btn',
                {
                  onclick: () => void openDevConsole(attrs.windowHost),
                  title: t('diagnostics', 'openDevConsoleTitle'),
                },
                t('diagnostics', 'openDevConsole'),
              )
            : undefined,
        ]),

        m('section.diagnostics-section', [
          m('h2', t('diagnostics', 'versionInformation')),
          m('dl', [
            m('dt', t('diagnostics', 'frontendVersion')),
            m('dd', diag.frontendVersion || '(unknown)'),
            m('dt', t('diagnostics', 'backendVersion')),
            m('dd', diag.backendVersion || '(unknown)'),
            ...(diag.tauriVersion !== undefined
              ? [m('dt', t('diagnostics', 'tauriVersion')), m('dd', diag.tauriVersion)]
              : []),
            m('dt', t('diagnostics', 'platform')),
            m('dd', diag.platform),
            m('dt', t('diagnostics', 'updateChannel')),
            m(
              'dd',
              t(
                'diagnostics',
                current.betaUpdates === true ? 'updateChannelBeta' : 'updateChannelStable',
              ),
            ),
          ]),
        ]),

        m('section.diagnostics-section', [
          m('h2', t('diagnostics', 'runtimeCapabilities')),
          m('dl', [
            m('dt', t('diagnostics', 'runtime')),
            m('dd', diag.runtimeCapabilities.runtime ?? t('diagnostics', 'unknown')),
            m('dt', t('diagnostics', 'nativeMenus')),
            m(
              'dd',
              diag.runtimeCapabilities.nativeMenus
                ? t('diagnostics', 'yes')
                : t('diagnostics', 'no'),
            ),
            m('dt', t('diagnostics', 'platformContextMenu')),
            m(
              'dd',
              diag.runtimeCapabilities.platformContextMenu
                ? t('diagnostics', 'yes')
                : t('diagnostics', 'no'),
            ),
            m('dt', t('diagnostics', 'nativeFileIcons')),
            m(
              'dd',
              diag.runtimeCapabilities.nativeFileIcons
                ? t('diagnostics', 'yes')
                : t('diagnostics', 'no'),
            ),
            m('dt', t('diagnostics', 'finderAliases')),
            m(
              'dd',
              diag.runtimeCapabilities.finderAliases
                ? t('diagnostics', 'yes')
                : t('diagnostics', 'no'),
            ),
            m('dt', t('diagnostics', 'systemTrash')),
            m(
              'dd',
              diag.runtimeCapabilities.systemTrash
                ? t('diagnostics', 'yes')
                : t('diagnostics', 'no'),
            ),
            m('dt', t('diagnostics', 'plugins')),
            m(
              'dd',
              diag.runtimeCapabilities.plugins ? t('diagnostics', 'yes') : t('diagnostics', 'no'),
            ),
            m('dt', t('diagnostics', 'semanticComponentAuthority')),
            m('dd', diag.runtimeCapabilities.semanticComponentAuthority),
            m('dt', t('diagnostics', 'semanticRuntimeExecutableDownload')),
            m('dd', diag.runtimeCapabilities.semanticRuntimeExecutableDownload),
          ]),
        ]),

        m('section.diagnostics-section', [
          m('h2', t('diagnostics', 'connectionState')),
          m('dl', [
            m('dt', t('diagnostics', 'status')),
            m(
              'dd',
              m(
                'span',
                {
                  class: diag.connectionState.connected ? 'status-ok' : 'status-error',
                },
                [
                  diag.connectionState.connected ? '✓' : '✗',
                  ' ',
                  diag.connectionState.statusMessage,
                ],
              ),
            ),
            m('dt', t('diagnostics', 'eventsReceived')),
            m('dd', diag.connectionState.eventsReceived.toString()),
            m('dt', t('diagnostics', 'uptime')),
            m('dd', formatDuration(diag.connectionState.uptimeSeconds)),
            ...(diag.connectionState.lastEventReceived !== undefined
              ? [
                  m('dt', t('diagnostics', 'lastEvent')),
                  m('dd', formatDateTime(diag.connectionState.lastEventReceived)),
                ]
              : []),
          ]),
        ]),

        diag.loadedPlugins.length > 0
          ? m('section.diagnostics-section', [
              m('h2', t('diagnostics', 'loadedPluginsCount', { count: diag.loadedPlugins.length })),
              m(
                'ul.plugin-list',
                diag.loadedPlugins.map((plugin) =>
                  m('li', [
                    m('span.plugin-name', plugin.name),
                    ' ',
                    m('span.plugin-status', [
                      plugin.enabled ? t('diagnostics', 'enabled') : t('diagnostics', 'disabled'),
                      plugin.errorCount > 0
                        ? ` ${t('diagnostics', 'errorsCount', { count: plugin.errorCount })}`
                        : '',
                    ]),
                  ]),
                ),
              ),
            ])
          : m('section.diagnostics-section', [
              m('h2', t('diagnostics', 'loadedPlugins')),
              m('p', t('diagnostics', 'noPluginsLoaded')),
            ]),

        m('section.diagnostics-section', [
          m('h2', t('diagnostics', 'operationQueue')),
          m('dl', [
            m('dt', t('diagnostics', 'queued')),
            m('dd', diag.operationQueueStatus.queuedCount.toString()),
            m('dt', t('diagnostics', 'running')),
            m('dd', diag.operationQueueStatus.runningCount.toString()),
            m('dt', t('diagnostics', 'paused')),
            m('dd', diag.operationQueueStatus.pausedCount.toString()),
            m('dt', t('diagnostics', 'completed')),
            m('dd', diag.operationQueueStatus.completedCount.toString()),
          ]),
        ]),

        diag.recentErrors.length > 0
          ? m('section.diagnostics-section', [
              m('h2', t('diagnostics', 'recentErrorsCount', { count: diag.recentErrors.length })),
              m(
                'button.copy-btn',
                {
                  onclick: () => void copyToClipboard(formatRecentErrors(diag.recentErrors)),
                  title: t('diagnostics', 'copyErrorsTitle'),
                },
                t('diagnostics', 'copyErrors'),
              ),
              m(
                'div.errors-list',
                diag.recentErrors.map((error) =>
                  m('div.error-entry', [
                    m('strong', error.code),
                    ' ',
                    m('span.timestamp', formatDateTime(error.timestamp)),
                    m('p', error.message),
                    error.context === undefined ? undefined : m('pre.error-context', error.context),
                  ]),
                ),
              ),
            ])
          : m('section.diagnostics-section', [
              m('h2', t('diagnostics', 'recentErrors')),
              m('p', t('diagnostics', 'noRecentErrors')),
            ]),
      ]);
    },
  };
};

function formatDuration(seconds: number): string {
  if (seconds < 60) return `${seconds}s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  return `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`;
}

async function copyDiagnosticsToClipboard(
  diag: DiagnosticsView,
  betaUpdates: boolean,
): Promise<void> {
  const lines = [
    '=== Application Diagnostics ===',
    `Frontend: ${diag.frontendVersion}`,
    `Backend: ${diag.backendVersion}`,
    diag.tauriVersion !== undefined ? `Tauri: ${diag.tauriVersion}` : null,
    `Platform: ${diag.platform}`,
    `Update channel: ${betaUpdates ? 'beta' : 'stable'}`,
    `Runtime: ${diag.runtimeCapabilities.runtime ?? 'Unknown'}`,
    `Semantic component authority: ${diag.runtimeCapabilities.semanticComponentAuthority}`,
    `Semantic executable download: ${diag.runtimeCapabilities.semanticRuntimeExecutableDownload}`,
    '',
    '=== Connection ===',
    `Status: ${diag.connectionState.statusMessage}`,
    `Events received: ${diag.connectionState.eventsReceived}`,
    `Uptime: ${formatDuration(diag.connectionState.uptimeSeconds)}`,
    '',
    `=== Plugins (${diag.loadedPlugins.length}) ===`,
    ...diag.loadedPlugins.map(
      (p) =>
        `  ${p.name} v${p.version} [${p.enabled ? 'enabled' : 'disabled'}]${p.errorCount > 0 ? ` ${p.errorCount} errors` : ''}`,
    ),
    '',
    `=== Recent Errors (${diag.recentErrors.length}) ===`,
    formatRecentErrors(diag.recentErrors),
  ]
    .filter((l) => l !== null)
    .join('\n');

  await copyToClipboard(lines);
}

function formatRecentErrors(errors: DiagnosticsView['recentErrors']): string {
  return errors
    .map(
      (error) =>
        `  [${error.timestamp}] ${error.code}: ${error.message}${
          error.context === undefined ? '' : `\n    ${error.context.replaceAll('\n', '\n    ')}`
        }`,
    )
    .join('\n');
}

/** Shows a toast whose text is set as text, never parsed as markup. */
function toastText(text: string, warning = false): void {
  const message = document.createElement('span');
  message.textContent = text;
  toast({ html: message.outerHTML, ...(warning ? { className: 'fm-toast-warning' } : {}) });
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Copies text and reports the outcome: a denied clipboard must not fail silently. */
async function copyToClipboard(text: string): Promise<void> {
  try {
    await writeSystemClipboardText(text);
    toastText(t('diagnostics', 'copiedToClipboard'));
  } catch (error) {
    toastText(t('diagnostics', 'copyFailed', { error: errorText(error) }), true);
  }
}

async function openDevConsole(host: Pick<WindowHostClient, 'openDevtools'>): Promise<void> {
  try {
    await host.openDevtools();
  } catch (error) {
    toastText(t('diagnostics', 'devConsoleFailed', { error: errorText(error) }), true);
  }
}
