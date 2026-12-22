import type { FileManagerClient } from '../api/client/file-manager-client';
import { mapThumbnailStats } from '../features/image-map/thumbnail-image';
import type { PaneId } from '../models';
import { hasPerfSink, perfStat } from '../utilities/perf';
import { ui } from './panels';
import type { ShellState } from './shell-state';

const CACHE_STATS_INTERVAL_MS = 30_000;
const VOLUME_POLL_INTERVAL_MS = 10_000;

/** What the window-activity listeners act on. */
export interface WindowActivityDeps {
  readonly shellState: ShellState;
  readonly refetchAffectedPanes: (
    paneId?: PaneId,
    options?: { readonly background?: boolean },
  ) => void;
  readonly activatePane: (client: FileManagerClient, paneId: PaneId) => Promise<void>;
}

/** Window focus, tab visibility and the periodic timers that keep the shell's view honest. */
export interface WindowActivity {
  /** Registers the focus and visibility listeners and starts the polling timers. */
  start(): void;
  /** Removes the listeners and stops the timers. */
  stop(): void;
}

export function createWindowActivity(deps: WindowActivityDeps): WindowActivity {
  const { shellState, refetchAffectedPanes, activatePane } = deps;
  let volumePollTimer: number | undefined;
  let cacheStatsTimer: number | undefined;

  /** Minimum gap between focus-triggered revalidations (focus can fire in bursts). */
  const FOCUS_REVALIDATE_MIN_INTERVAL_MS = 2_000;

  /**
   * Safety net behind the filesystem watchers: events can be missed (coalesced FSEvents, a watcher
   * that died, a stream that lagged), and the user returning to the window is the moment they would
   * notice a stale folder. A background reload is cheap and publishes nothing visible if unchanged.
   */
  function revalidateDirectoriesOnReturn(): void {
    const now = Date.now();
    if (now - shellState.lastFocusRevalidation < FOCUS_REVALIDATE_MIN_INTERVAL_MS) return;
    shellState.lastFocusRevalidation = now;
    refetchAffectedPanes(undefined, { background: true });
  }

  /** Restores real DOM keyboard focus to the active pane whenever the OS window regains it (e.g.
   * alt-tabbing back into the app). Without this, `document.activeElement` is left wherever it was
   * before the app lost focus (often nowhere useful), so the cursor row still *looks* highlighted
   * but arrow keys silently do nothing until the user clicks a row to re-establish focus manually. */
  function handleWindowFocus(): void {
    void shellState.workspaceController.refreshVolumes();
    const openModals = document.querySelectorAll<HTMLElement>('.modal.active[aria-modal="true"]');
    const openModal = openModals.item(openModals.length - 1);
    if (openModal !== null) {
      if (!openModal.contains(document.activeElement)) {
        const defaultAction =
          openModal.querySelector<HTMLElement>('.mm-dialog-primary-action:not([disabled])') ??
          openModal.querySelector<HTMLElement>('.fm-permanent-delete-confirm:not([disabled])');
        const firstControl = openModal.querySelector<HTMLElement>(
          'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled])',
        );
        (defaultAction ?? firstControl ?? openModal).focus();
      }
      return;
    }
    revalidateDirectoriesOnReturn();
    const activePaneId = ui(shellState).workspace?.activePaneId;
    if (activePaneId === undefined) return;
    if (shellState.focusPane !== undefined) shellState.focusPane(activePaneId);
    else void activatePane(shellState.client, activePaneId);
  }

  /** Periodic cache-size statistics for memory diagnostics (desktop log, `stat-cache` entries). */
  function reportCacheStats(): void {
    if (!hasPerfSink() || document.hidden) return;
    const sum = (arrays: Iterable<{ readonly length: number }>): number => {
      let total = 0;
      for (const array of arrays) total += array.length;
      return total;
    };
    const thumbnails = shellState.thumbnailLoader?.stats();
    const icons = shellState.nativeIconLoader?.stats();
    const mapThumbnails = mapThumbnailStats();
    perfStat('cache', {
      directorySessions: shellState.directories.size,
      directoryEntries: sum([...shellState.directories.values()].map((view) => view.entries)),
      sortedCopies: shellState.sortedEntries.size,
      sortedEntries: sum([...shellState.sortedEntries.values()].map((cached) => cached.entries)),
      filteredCopies: shellState.filteredEntries.size,
      filteredEntries: sum(
        [...shellState.filteredEntries.values()].map((cached) => cached.entries),
      ),
      viewers: shellState.viewerByTab.size,
      thumbnails: thumbnails?.count ?? 0,
      thumbnailMChars: Math.round((thumbnails?.chars ?? 0) / 1_000_000),
      icons: icons?.count ?? 0,
      iconKChars: Math.round((icons?.chars ?? 0) / 1_000),
      mapThumbnails: mapThumbnails.count,
      mapThumbnailMChars: Math.round(mapThumbnails.chars / 1_000_000),
    });
  }

  function handleVisibilityChange(): void {
    if (document.visibilityState === 'visible') {
      revalidateDirectoriesOnReturn();
      void shellState.workspaceController.refreshVolumes();
    }
  }

  return {
    start() {
      window.addEventListener('focus', handleWindowFocus);
      cacheStatsTimer = window.setInterval(reportCacheStats, CACHE_STATS_INTERVAL_MS);
      // A drive plugged in while Procyon stays focused raises no window event, so poll gently.
      volumePollTimer = window.setInterval(() => {
        if (document.visibilityState === 'visible') {
          void shellState.workspaceController.refreshVolumes();
          void shellState.workspaceController.refreshNetworkHosts();
        }
      }, VOLUME_POLL_INTERVAL_MS);
      document.addEventListener('visibilitychange', handleVisibilityChange);
    },
    stop() {
      window.removeEventListener('focus', handleWindowFocus);
      if (volumePollTimer !== undefined) window.clearInterval(volumePollTimer);
      if (cacheStatsTimer !== undefined) window.clearInterval(cacheStatsTimer);
      volumePollTimer = undefined;
      cacheStatsTimer = undefined;
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    },
  };
}
