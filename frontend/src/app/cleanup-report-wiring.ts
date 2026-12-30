import m from 'mithril';
import type { FileManagerClient } from '../api/client/file-manager-client';
import { CleanupReportDialog } from '../features/cleanup-report/cleanup-report-dialog';
import type { EntrySummary, Location } from '../models';

export interface CleanupReportHost {
  client(): FileManagerClient;
  /** The folder of the active pane and what it has loaded. */
  activeFolder():
    | { location: Location; entries: readonly EntrySummary[]; partial: boolean }
    | undefined;
  trash(locations: readonly Location[]): void;
  deletePermanently(locations: readonly Location[]): void;
}

/** Opens the clean-up report over the active pane (task 0308). */
export function createCleanupReportWiring(host: CleanupReportHost) {
  let open: Location | undefined;
  return {
    runAction(actionId: string): boolean {
      if (actionId !== 'core.cleanupReport') return false;
      open = host.activeFolder()?.location;
      m.redraw();
      return true;
    },
    view(): m.Children {
      if (open === undefined) return undefined;
      const current = host.activeFolder();
      // Navigating away ends the report.
      if (current === undefined || current.location.uri !== open.uri) {
        open = undefined;
        return undefined;
      }
      const { location, entries, partial } = current;
      const segments = location.uri.split('/').filter(Boolean);
      return m(CleanupReportDialog, {
        folderName: decodeURIComponent(segments.at(-1) ?? location.uri),
        folder: location,
        entries,
        partial,
        countFiles: async (folder) =>
          (await host.client().calculateFolderSize({ location: folder })).fileCount,
        trash: host.trash,
        deletePermanently: host.deletePermanently,
        close: () => {
          open = undefined;
          m.redraw();
        },
      });
    },
  };
}
