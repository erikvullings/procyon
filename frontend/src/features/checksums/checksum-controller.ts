import type { OperationClient } from '../../api/client/operation-client.ts';
import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import { t } from '../../i18n';
import type {
  ChecksumAlgorithm,
  DuplicateGroup,
  EntrySummary,
  Location,
  WorkspaceProjection,
} from '../../models';
import {
  type ChecksumState,
  type DuplicateKeepRule,
  type DuplicateState,
  duplicateSelectionKeeping,
  selectedLocations,
  withChecksumBatch,
  withChecksumCleared,
  withChecksumError,
  withChecksumJobStarted,
  withChecksumSaved,
  withDuplicateCleared,
  withDuplicateError,
  withDuplicateProgress,
  withDuplicateResults,
  withDuplicateScanStarted,
  withDuplicateSelection,
  withDuplicateSelectionCleared,
  withDuplicateSelectionToggled,
  withVerificationReport,
} from './checksum-state';

/** Context required by ChecksumController for state access and dependencies. */
export interface ChecksumControllerContext {
  getChecksumState(): ChecksumState;
  setChecksumState(next: ChecksumState): void;
  getDuplicateState(): DuplicateState;
  setDuplicateState(next: DuplicateState): void;
  getWorkspace(): WorkspaceProjection | undefined;
  getClient(): OperationClient & WorkspaceClient;
  /** The entries currently selected in the active pane. */
  getSelectedEntries(): readonly EntrySummary[];
  /** The active pane's current directory, used as the duplicate-scan root. */
  getActiveLocation(): Location | undefined;
  /**
   * Hands locations to the application's existing delete-with-confirmation
   * flow. Duplicate review deliberately does not implement its own deletion
   * (spec §35, task 0077): it reuses the audited path every other delete goes
   * through, so confirmation, conflict handling and undo behave identically.
   */
  requestDelete(locations: readonly Location[]): void;
  redraw(): void;
}

/** Controller interface for checksum and duplicate-detection features (task 0077). */
export interface ChecksumController {
  /** Starts a checksum job over the active pane's selection. */
  calculateChecksums(algorithms: readonly ChecksumAlgorithm[], sources?: readonly Location[]): void;

  /** Cancels the active checksum job, if any, and clears its panel. */
  cancelChecksums(): void;

  /** Clears the checksum panel without cancelling anything. */
  closeChecksums(): void;

  /** Copies the current results to the clipboard as checksum-file text. */
  copyChecksums(algorithm: ChecksumAlgorithm): Promise<string | undefined>;

  /** Renders the current results as checksum-file text for saving. */
  renderChecksumFile(
    algorithm: ChecksumAlgorithm,
  ): Promise<{ suggestedName: string; content: string } | undefined>;

  /** The filename a save should default to, e.g. `checksums.sha256`. */
  suggestedFileName(algorithm: ChecksumAlgorithm): string;

  /**
   * Writes the results to `fileName` in the active pane's directory.
   *
   * Resolves to the saved location, or `undefined` if the save could not be
   * attempted or failed (in which case the error is on the state).
   */
  saveChecksumFile(
    algorithm: ChecksumAlgorithm,
    fileName: string,
    options?: { overwrite?: boolean },
  ): Promise<Location | undefined>;

  /** Verifies the current results against an existing checksum file's text. */
  verifyAgainst(content: string): void;

  /** Starts a duplicate scan rooted at the active pane's directory. */
  findDuplicates(): void;

  /** Cancels the active duplicate scan and clears its panel. */
  cancelDuplicateScan(): void;

  /** Clears the duplicate panel without cancelling anything. */
  closeDuplicates(): void;

  /** Ticks or unticks one duplicate path for deletion. */
  toggleDuplicateSelection(uri: string): void;

  /** Ticks every copy except the newest or oldest in each group. */
  selectDuplicatesKeeping(rule: DuplicateKeepRule): void;

  /** Unticks every duplicate path. */
  clearDuplicateSelection(): void;

  /** Sends every ticked duplicate through the normal delete-with-confirmation flow. */
  deleteSelectedDuplicates(): void;

  /** Applies the terminal `duplicates.resultsReady` event. */
  handleDuplicateResults(
    scanId: string,
    groups: readonly DuplicateGroup[],
    isCancelled: boolean,
    warningsCount: number,
  ): void;
}

function message(error: unknown, fallback: string): string {
  return error instanceof Error ? error.message : fallback;
}

/** Factory function to create a ChecksumController. */
/**
 * Reads a running job's results page by page until the backend reports it
 * complete, appending each new page. Progress and completion come from this
 * paged API rather than the event stream, so they never stall on a missed event.
 */
async function pollChecksumJob(context: ChecksumControllerContext, jobId: string): Promise<void> {
  const isCurrent = (): boolean => context.getChecksumState().jobId === jobId;
  try {
    for (;;) {
      if (!isCurrent()) return;
      const offset = context.getChecksumState().entries.length;
      const page = await context.getClient().getChecksums(jobId, { offset, limit: 500 });
      if (!isCurrent()) return;
      context.setChecksumState(
        withChecksumBatch(
          context.getChecksumState(),
          jobId,
          page.entries,
          page.isComplete && !page.hasMore,
          page.isCancelled,
        ),
      );
      context.redraw();
      if (page.isComplete && !page.hasMore) return;
      if (page.hasMore || page.entries.length > 0) continue;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  } catch {
    // A transient read failure must not strand the progress count: retry while the job is tracked.
    if (isCurrent()) {
      await new Promise((resolve) => setTimeout(resolve, 500));
      void pollChecksumJob(context, jobId);
    }
  }
}

/**
 * Waits for a duplicate scan's groups from the paged API. Groups are only
 * available once the scan completes, and reading them is more reliable than
 * waiting for the terminal event, which a missed delivery would leave pending.
 */
async function pollDuplicateScan(
  context: ChecksumControllerContext,
  scanId: string,
): Promise<void> {
  const isCurrent = (): boolean => context.getDuplicateState().scanId === scanId;
  try {
    for (;;) {
      if (!isCurrent()) return;
      const first = await context.getClient().getDuplicateScan(scanId, { offset: 0, limit: 500 });
      if (!isCurrent()) return;
      if (!first.isComplete) {
        if (first.progress !== undefined) {
          context.setDuplicateState(
            withDuplicateProgress(context.getDuplicateState(), scanId, first.progress),
          );
          context.redraw();
        }
        await new Promise((resolve) => setTimeout(resolve, 250));
        continue;
      }
      const groups = [...first.groups];
      let page = first;
      while (page.hasMore) {
        page = await context
          .getClient()
          .getDuplicateScan(scanId, { offset: groups.length, limit: 500 });
        groups.push(...page.groups);
      }
      if (!isCurrent()) return;
      context.setDuplicateState(
        withDuplicateResults(
          context.getDuplicateState(),
          scanId,
          groups,
          first.isCancelled,
          first.warningsCount,
        ),
      );
      context.redraw();
      return;
    }
  } catch {
    // A transient read failure must not leave the scan spinning: retry while it is tracked.
    if (isCurrent()) {
      await new Promise((resolve) => setTimeout(resolve, 500));
      void pollDuplicateScan(context, scanId);
    }
  }
}

export function createChecksumController(context: ChecksumControllerContext): ChecksumController {
  return {
    calculateChecksums(
      algorithms: readonly ChecksumAlgorithm[],
      sources?: readonly Location[],
    ): void {
      const workspace = context.getWorkspace();
      if (workspace === undefined) return;
      const locations =
        sources ??
        context
          .getSelectedEntries()
          .filter((entry) => entry.kind === 'file')
          .map((entry) => entry.location);
      if (locations.length === 0) {
        context.setChecksumState(
          withChecksumError(context.getChecksumState(), t('checksums', 'selectFilesToCalculate')),
        );
        context.redraw();
        return;
      }
      if (algorithms.length === 0) return;

      const previousId = context.getChecksumState().jobId;
      if (previousId !== undefined) {
        void context
          .getClient()
          .cancelChecksums(previousId)
          .catch(() => undefined);
      }

      void context
        .getClient()
        .startChecksums({
          workspaceId: workspace.id,
          entries: [...locations],
          algorithms: [...algorithms],
        })
        .then((result) => {
          context.setChecksumState(
            withChecksumJobStarted(result.jobId, algorithms, locations.length),
          );
          context.redraw();
          void pollChecksumJob(context, result.jobId);
        })
        .catch((error: unknown) => {
          context.setChecksumState(
            withChecksumError(
              context.getChecksumState(),
              message(error, t('checksums', 'unableToStartCalculation')),
            ),
          );
          context.redraw();
        });
    },

    cancelChecksums(): void {
      const { jobId } = context.getChecksumState();
      if (jobId === undefined) return;
      void context
        .getClient()
        .cancelChecksums(jobId)
        .catch(() => undefined);
      context.setChecksumState(withChecksumCleared());
      context.redraw();
    },

    closeChecksums(): void {
      context.setChecksumState(withChecksumCleared());
      context.redraw();
    },

    async copyChecksums(algorithm: ChecksumAlgorithm): Promise<string | undefined> {
      const file = await this.renderChecksumFile(algorithm);
      return file?.content;
    },

    async renderChecksumFile(
      algorithm: ChecksumAlgorithm,
    ): Promise<{ suggestedName: string; content: string } | undefined> {
      const { jobId } = context.getChecksumState();
      if (jobId === undefined) return undefined;
      try {
        return await context.getClient().renderChecksumFile(jobId, algorithm);
      } catch (error: unknown) {
        context.setChecksumState(
          withChecksumError(
            context.getChecksumState(),
            message(error, t('checksums', 'unableToRenderFile')),
          ),
        );
        context.redraw();
        return undefined;
      }
    },

    suggestedFileName(algorithm: ChecksumAlgorithm): string {
      return `checksums.${algorithm}`;
    },

    async saveChecksumFile(
      algorithm: ChecksumAlgorithm,
      fileName: string,
      options?: { overwrite?: boolean },
    ): Promise<Location | undefined> {
      const { jobId } = context.getChecksumState();
      const directory = context.getActiveLocation();
      const trimmed = fileName.trim();
      if (jobId === undefined || directory === undefined || trimmed === '') return undefined;

      // Join onto the pane's directory URI rather than asking the host for a
      // native save dialog, so the file lands in the filesystem the user is
      // actually browsing and both hosts behave identically.
      const base = directory.uri.endsWith('/') ? directory.uri.slice(0, -1) : directory.uri;
      const destination: Location = {
        providerId: directory.providerId,
        uri: `${base}/${encodeURIComponent(trimmed)}`,
      };
      try {
        const saved = await context.getClient().saveChecksumFile(jobId, {
          destination,
          algorithm,
          ...(options?.overwrite === undefined ? {} : { overwrite: options.overwrite }),
        });
        context.setChecksumState(withChecksumSaved(context.getChecksumState(), saved.location));
        context.redraw();
        return saved.location;
      } catch (error: unknown) {
        context.setChecksumState(
          withChecksumError(
            context.getChecksumState(),
            message(error, t('checksums', 'unableToSaveFile')),
          ),
        );
        context.redraw();
        return undefined;
      }
    },

    verifyAgainst(content: string): void {
      const { jobId } = context.getChecksumState();
      if (jobId === undefined) return;
      void context
        .getClient()
        .verifyChecksumFile(jobId, content)
        .then((report) => {
          context.setChecksumState(withVerificationReport(context.getChecksumState(), report));
          context.redraw();
        })
        .catch((error: unknown) => {
          context.setChecksumState(
            withChecksumError(
              context.getChecksumState(),
              message(error, t('checksums', 'unableToVerify')),
            ),
          );
          context.redraw();
        });
    },

    findDuplicates(): void {
      const workspace = context.getWorkspace();
      const root = context.getActiveLocation();
      if (workspace === undefined || root === undefined) return;

      const previousId = context.getDuplicateState().scanId;
      if (previousId !== undefined) {
        void context
          .getClient()
          .cancelDuplicateScan(previousId)
          .catch(() => undefined);
      }

      void context
        .getClient()
        .startDuplicateScan({ workspaceId: workspace.id, roots: [root] })
        .then((result) => {
          context.setDuplicateState(withDuplicateScanStarted(result.scanId, [root]));
          context.redraw();
          void pollDuplicateScan(context, result.scanId);
        })
        .catch((error: unknown) => {
          context.setDuplicateState(
            withDuplicateError(
              context.getDuplicateState(),
              message(error, t('checksums', 'unableToStartDuplicateDetection')),
            ),
          );
          context.redraw();
        });
    },

    cancelDuplicateScan(): void {
      const { scanId } = context.getDuplicateState();
      if (scanId === undefined) return;
      void context
        .getClient()
        .cancelDuplicateScan(scanId)
        .catch(() => undefined);
      context.setDuplicateState(withDuplicateCleared());
      context.redraw();
    },

    closeDuplicates(): void {
      context.setDuplicateState(withDuplicateCleared());
      context.redraw();
    },

    toggleDuplicateSelection(uri: string): void {
      context.setDuplicateState(withDuplicateSelectionToggled(context.getDuplicateState(), uri));
      context.redraw();
    },

    selectDuplicatesKeeping(rule: DuplicateKeepRule): void {
      const state = context.getDuplicateState();
      context.setDuplicateState(
        withDuplicateSelection(state, duplicateSelectionKeeping(state.groups, rule)),
      );
      context.redraw();
    },

    clearDuplicateSelection(): void {
      context.setDuplicateState(withDuplicateSelectionCleared(context.getDuplicateState()));
      context.redraw();
    },

    deleteSelectedDuplicates(): void {
      const locations = selectedLocations(context.getDuplicateState());
      if (locations.length === 0) return;
      // Hand off to the shared delete flow; it owns the confirmation dialog.
      context.requestDelete(locations);
      context.setDuplicateState(withDuplicateSelectionCleared(context.getDuplicateState()));
      context.redraw();
    },

    handleDuplicateResults(
      scanId: string,
      groups: readonly DuplicateGroup[],
      isCancelled: boolean,
      warningsCount: number,
    ): void {
      context.setDuplicateState(
        withDuplicateResults(
          context.getDuplicateState(),
          scanId,
          groups,
          isCancelled,
          warningsCount,
        ),
      );
      context.redraw();
    },
  };
}
