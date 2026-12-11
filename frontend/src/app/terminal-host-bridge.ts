import { configureChatModelName, loadChatModelName } from '../features/chat/chat-model-name';
import type { TerminalPermissions } from '../features/terminal/permissions-command';
import type { TerminalRemember } from '../features/terminal/remember-command';
import {
  type TerminalModels,
  type TerminalPaneContext,
  terminalHost,
} from '../features/terminal/terminal-drawer';
import { fileUriOfPath } from '../features/terminal/terminal-paths';
import type { EntrySummary, Location, PaneId } from '../models';
import { setUi, ui } from './panels';
import type { ShellState } from './shell-state';

/** What the terminal drawer asks of the shell: following folders, completion, assistant context. */
export interface TerminalHostBridge {
  /** The terminal's shell moved to a folder on `host`: the active pane goes there too. */
  followFolder(host: string, path: string): void;
  folderNames(location: Location): Promise<readonly string[]>;
  models: TerminalModels;
  paneContext(): TerminalPaneContext;
  /** The saved permission rules the terminal's `/permissions` lists and edits (task 0409). */
  permissions: TerminalPermissions;
  /** Stores a lesson in the person's words for `/remember` (task 0410). */
  remember: TerminalRemember;
}

export interface TerminalHostBridgeDeps {
  readonly shellState: ShellState;
  readonly activeDirectory: () => { paneId: PaneId; location: Location } | undefined;
  readonly activeTabKey: (paneId: PaneId) => string;
}

export function createTerminalHostBridge(deps: TerminalHostBridgeDeps): TerminalHostBridge {
  const { shellState, activeDirectory, activeTabKey } = deps;
  /** The terminal's shell moved to a folder on `host`: the active pane goes there too. */
  function followTerminalFolder(host: string, path: string): void {
    const active = activeDirectory();
    if (active === undefined || terminalHost(active.location) !== host) return;
    const uri =
      host === 'local'
        ? fileUriOfPath(path)
        : `${host}${fileUriOfPath(path).slice('file://'.length)}`;
    if (uri === active.location.uri) return;
    void shellState.navigation.navigate(active.paneId, {
      providerId: active.location.providerId,
      uri,
    });
  }

  /** One listing session for every terminal completion, so they never pile up in the backend. */
  const terminalListingPaneId = crypto.randomUUID();

  /**
   * The names in a folder for `@name` completion in the terminal (folders end with `/`). The
   * active pane's own listing answers when it shows that folder (always so while the terminal and
   * pane follow each other); any other folder is listed in a session of its own.
   */
  /** The chat models the terminal's `/model` lists and switches between (task 0343). */
  configureChatModelName(() => loadChatModelName(shellState.client));
  const terminalModels: TerminalModels = {
    list: async () => {
      const [profiles, roles] = await Promise.all([
        shellState.client.listLlmProfiles(),
        shellState.client.listLlmRoles(),
      ]);
      return { profiles, chat: roles.chat };
    },
    discover: (profileId) => shellState.client.discoverLlmProfileModels(profileId),
    select: async (choice) => {
      const roles = await shellState.client.listLlmRoles();
      await shellState.client.setLlmRole('chat', {
        profileId: choice.profileId,
        model: choice.model,
        allowCloud: roles.chat?.allowCloud ?? false,
      });
    },
  };

  async function terminalFolderNames(location: Location): Promise<readonly string[]> {
    const label = (entry: EntrySummary) =>
      entry.kind === 'directory' ? `${entry.name}/` : entry.name;
    const activePaneId = ui(shellState).workspace?.activePaneId;
    const shown =
      activePaneId === undefined
        ? undefined
        : shellState.directories.get(activeTabKey(activePaneId));
    if (shown?.location?.uri === location.uri && shown.entries.length > 0) {
      return shown.entries.map(label);
    }
    const workspaceId = ui(shellState).workspace?.id;
    if (workspaceId === undefined) return [];
    const snapshot = await shellState.client.listDirectory({
      workspaceId,
      paneId: terminalListingPaneId,
      requestId: crypto.randomUUID(),
      location,
      showHidden: true,
    });
    return snapshot.entries.map(label);
  }

  /** What the terminal assistant may be told about the active pane (task 0336). */
  function terminalPaneContext(): TerminalPaneContext {
    const paneId = ui(shellState).workspace?.activePaneId;
    if (paneId === undefined) return { listing: [], selected: [] };
    const key = activeTabKey(paneId);
    const entries = shellState.directories.get(key)?.entries ?? [];
    const selectedIds = new Set(shellState.selections.get(key)?.selectedEntryIds ?? []);
    const label = (entry: EntrySummary) =>
      entry.kind === 'directory' ? `${entry.name}/` : entry.name;
    const otherPaneId = ui(shellState).workspace?.paneOrder.find((id) => id !== paneId);
    return {
      listing: entries.map(label).sort((a, b) => a.localeCompare(b)),
      selected: entries.filter((entry) => selectedIds.has(entry.id)).map(label),
      otherFolder:
        otherPaneId === undefined
          ? undefined
          : shellState.directories.get(activeTabKey(otherPaneId))?.location?.uri,
    };
  }
  const terminalPermissions: TerminalPermissions = {
    list: async () => (await shellState.client.getSettings()).agentPermissions.rules,
    remove: async (rule) => {
      const settings = await shellState.client.getSettings();
      const rules = [...settings.agentPermissions.rules];
      const at = rules.findIndex(
        (candidate) =>
          candidate.tool === rule.tool &&
          candidate.pattern === rule.pattern &&
          candidate.permission === rule.permission &&
          candidate.learned === true,
      );
      if (at < 0) return;
      rules.splice(at, 1);
      setUi(
        shellState,
        'currentSettings',
        await shellState.client.updateSettings({
          ...settings,
          agentPermissions: { ...settings.agentPermissions, rules },
        }),
      );
    },
  };
  return {
    followFolder: followTerminalFolder,
    folderNames: terminalFolderNames,
    models: terminalModels,
    paneContext: terminalPaneContext,
    permissions: terminalPermissions,
    remember: async (words) => {
      await shellState.client.rememberAgentLesson({ words });
    },
  };
}
