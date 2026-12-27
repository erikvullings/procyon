import type { FileManagerClient } from '../../api/client/file-manager-client';
import { setLocale } from '../../i18n';
import type {
  PaneId,
  PluginDescriptor,
  Settings,
  TabId,
  WorkspaceId,
  WorkspaceProjection,
} from '../../models';
import { applyActiveTheme } from '../../themes/apply-theme';
import { installPluginIconTheme, restoreDefaultIconTheme } from '../../themes/plugin-icon-theme';
import { THEMES, type ThemeSetting } from '../../themes/theme-registry';
import type { RuntimeKind } from '../../utilities/runtime';
import type { EntryFormatSettings } from '../entry-formatting/entry-formatting';
import { setNameSorting } from '../sorting/sorting';
import { dispatchWorkspaceCommand } from '../workspace/dispatch-workspace-command';

/** The live values the settings controller reads; read through `state()` at the moment of use. */
export interface SettingsControllerState {
  readonly settingsDialogOpen: boolean;
  readonly settingsDisclosureElement: HTMLDetailsElement | undefined;
  readonly currentSettings: Settings | undefined;
  readonly plugins: readonly PluginDescriptor[];
  readonly installedIconThemeId: string | undefined;
  readonly runtimeKind: RuntimeKind;
  readonly workspace: WorkspaceProjection | undefined;
  readonly directories: Map<string, unknown>;
  readonly navigation: { load(paneId: PaneId): Promise<unknown> };
  readonly client: FileManagerClient;
}

export interface SettingsControllerContext {
  state(): SettingsControllerState;

  setTheme(theme: ThemeSetting): void;
  setLoadedEntryFormatSettings(settings: EntryFormatSettings): void;
  setSettingsDialogOpen(open: boolean): void;
  setCurrentSettings(settings: Settings): void;
  setInstalledIconThemeId(id: string | undefined): void;
  setNativeIconLoaderEnabled(enabled: boolean): void;
  setWorkspace(ws: WorkspaceProjection): void;
  redraw(): void;
}

export interface SettingsController {
  applyAppearance(settings: Settings): void;
  applyShowHiddenFilesToAllTabs(client: FileManagerClient, showHidden: boolean): Promise<void>;
  applyCurrentShowHiddenSetting(
    client: FileManagerClient,
    workspaceId: WorkspaceId,
    paneId: PaneId,
    tabId: TabId,
    expectedRevision: number,
  ): Promise<void>;
  closeSettingsDialog(): void;
  applyIconTheme(themeId: string): void;
  syncTauriWindowBackground(): void;
  loadSettings(client: FileManagerClient): Promise<void>;
}

function entryFormatLocale(osLanguage: string, fallback: Settings['language']): string {
  try {
    return Intl.NumberFormat.supportedLocalesOf(osLanguage).length > 0 ? osLanguage : fallback;
  } catch (error) {
    if (error instanceof RangeError) return fallback;
    throw error;
  }
}

export function createSettingsController(context: SettingsControllerContext): SettingsController {
  function replaceWorkspace(next: WorkspaceProjection): void {
    context.setWorkspace(next);
  }

  function tabKey(paneId: PaneId, tabId: TabId): string {
    return `${paneId}:${tabId}`;
  }

  function activeTabKey(paneId: PaneId): string {
    const pane = context.state().workspace?.panesById[paneId];
    return tabKey(paneId, pane?.activeTabId ?? '');
  }

  return {
    applyAppearance(settings: Settings): void {
      const locale = entryFormatLocale(navigator.language, settings.language);
      context.setTheme(settings.theme);
      context.setLoadedEntryFormatSettings({
        dateFormat: settings.dateFormat,
        sizeFormat: settings.sizeFormat,
        locale,
      });
      setLocale(settings.language);
      setNameSorting(settings.nameSorting, settings.nameSortingLocale);
      document.documentElement.style.setProperty('--fm-font-size', `${settings.fontSize}px`);
      document.documentElement.style.setProperty('--fm-row-height', `${settings.rowHeight}px`);
      applyActiveTheme(settings.theme, settings.themes);
      this.applyIconTheme(settings.iconTheme);
      this.syncTauriWindowBackground();
    },

    async applyShowHiddenFilesToAllTabs(
      client: FileManagerClient,
      showHidden: boolean,
    ): Promise<void> {
      const workspace = context.state().workspace;
      if (workspace === undefined) return;
      const panesToReload = new Set<PaneId>();
      for (const paneId of workspace.paneOrder) {
        for (const tabId of workspace.panesById[paneId]?.tabOrder ?? []) {
          const current = context.state().workspace;
          const tab = current?.panesById[paneId]?.tabsById[tabId];
          if (current === undefined || tab === undefined || tab.view.showHidden === showHidden) {
            continue;
          }
          try {
            await dispatchWorkspaceCommand(
              client,
              {
                type: 'updateView',
                workspaceId: current.id,
                paneId,
                tabId,
                patch: { showHidden },
                expectedRevision: current.revision,
              },
              replaceWorkspace,
            );
          } catch {
            continue;
          }
          if (activeTabKey(paneId) === tabKey(paneId, tabId)) {
            panesToReload.add(paneId);
          } else {
            context.state().directories.delete(tabKey(paneId, tabId));
          }
        }
      }
      for (const paneId of panesToReload) void context.state().navigation.load(paneId);
    },

    async applyCurrentShowHiddenSetting(
      client: FileManagerClient,
      workspaceId: WorkspaceId,
      paneId: PaneId,
      tabId: TabId,
      expectedRevision: number,
    ): Promise<void> {
      if (context.state().currentSettings?.showHiddenFiles !== true) return;
      try {
        await dispatchWorkspaceCommand(
          client,
          {
            type: 'updateView',
            workspaceId,
            paneId,
            tabId,
            patch: { showHidden: true },
            expectedRevision,
          },
          replaceWorkspace,
        );
      } catch {
        // Best-effort: the tab still works, just without hidden files until manually toggled.
      }
    },

    closeSettingsDialog(): void {
      context.setSettingsDialogOpen(false);
      const settings = context.state().currentSettings;
      if (settings !== undefined) this.applyAppearance(settings);
      const disclosure = context.state().settingsDisclosureElement;
      if (disclosure !== undefined) disclosure.open = false;
      context.redraw();
    },

    applyIconTheme(themeId: string): void {
      if (themeId === 'native') {
        restoreDefaultIconTheme();
        context.setInstalledIconThemeId(themeId);
        context.setNativeIconLoaderEnabled(true);
        return;
      }
      context.setNativeIconLoaderEnabled(false);
      if (themeId === 'generic') {
        if (context.state().installedIconThemeId !== themeId) {
          restoreDefaultIconTheme();
          context.setInstalledIconThemeId(themeId);
        }
        return;
      }
      const plugin = context.state().plugins.find((candidate) => candidate.id === themeId);
      if (plugin?.iconTheme === undefined || !plugin.enabled) {
        if (context.state().installedIconThemeId !== undefined) restoreDefaultIconTheme();
        context.setInstalledIconThemeId(undefined);
        return;
      }
      if (themeId === context.state().installedIconThemeId) return;
      context.setInstalledIconThemeId(themeId);
      void installPluginIconTheme(context.state().client, plugin.id, plugin.iconTheme).then(
        () => context.redraw(),
        () => {
          restoreDefaultIconTheme();
          context.setInstalledIconThemeId(undefined);
          context.redraw();
        },
      );
    },

    syncTauriWindowBackground(): void {
      const styles = getComputedStyle(document.documentElement);
      const background = styles.getPropertyValue('--fm-surface-elevated').trim();
      if (background.length === 0) return;
      // 'auto' -> null lets the OS decide, matching the CSS @media fallback.
      // Choosing a custom theme also sets `theme` to the built-in it is based on.
      const theme = context.state().currentSettings?.theme;
      void context.state().client.windowHost.setWindowChrome({
        background,
        foreground: styles.getPropertyValue('--fm-text').trim(),
        theme: theme === undefined || theme === 'auto' ? null : THEMES[theme].base,
      });
    },

    async loadSettings(client: FileManagerClient): Promise<void> {
      try {
        const settings = await client.getSettings();
        context.setCurrentSettings(settings);
        this.applyAppearance(settings);
        await this.applyShowHiddenFilesToAllTabs(client, settings.showHiddenFiles);
        context.redraw();
      } catch (error) {
        // A transport failure leaves the application usable with defaults, but silently -
        // favourites, recent locations and every other persisted setting then look reset with
        // no visible explanation. Logging at least makes that diagnosable via devtools.
        console.error('Failed to load settings; continuing with defaults.', error);
      }
    },
  };
}
