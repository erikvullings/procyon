import type { OperationClient } from '../../api/client/operation-client.ts';
import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import { t } from '../../i18n';
import type {
  ComparisonCriteria,
  ComparisonEntry,
  StartComparisonRequest,
  WorkspaceProjection,
} from '../../models';
import {
  type ComparisonState,
  withComparisonBatch,
  withComparisonCleared,
  withComparisonError,
  withComparisonStarted,
  withDifferencesOnly,
} from './comparison-state';

/** Context required by ComparisonController for state access and dependencies. */
/** The live values the comparison controller reads; read through `state()` at the moment of use. */
export interface ComparisonControllerState {
  readonly comparison: ComparisonState;
  readonly workspace: WorkspaceProjection | undefined;
  readonly client: OperationClient & WorkspaceClient;
}

export interface ComparisonControllerContext {
  state(): ComparisonControllerState;

  setState(next: ComparisonState): void;
  redraw(): void;
}

/** Controller interface for directory-comparison operations (task 0075). */
/** The name and timestamp rules of a comparison (task 0514); unset fields keep the defaults. */
export type ComparisonRequestOptions = Pick<
  StartComparisonRequest,
  'caseInsensitive' | 'timestampToleranceSeconds' | 'ignoreHourShift'
>;

export interface ComparisonController {
  /** Compares the first two panes' current directories (the dual-pane MVP layout). */
  startComparison(criteria: ComparisonCriteria, options?: ComparisonRequestOptions): void;

  /** Cancels the active comparison, if any, and clears its overlay. */
  cancelComparison(): void;

  /** Toggles whether panes show only non-identical entries while a comparison is active. */
  setDifferencesOnly(value: boolean): void;

  /** Applies one streamed `comparison.resultsBatch` event to the active comparison's state. */
  handleResultsBatch(
    comparisonId: string,
    entries: readonly ComparisonEntry[],
    isComplete: boolean,
    warningsCount: number,
  ): void;
}

/** Factory function to create a ComparisonController. */
export function createComparisonController(
  context: ComparisonControllerContext,
): ComparisonController {
  return {
    startComparison(criteria: ComparisonCriteria, options?: ComparisonRequestOptions): void {
      const workspace = context.state().workspace;
      if (workspace === undefined) return;
      const [leftPaneId, rightPaneId] = workspace.paneOrder;
      if (leftPaneId === undefined || rightPaneId === undefined) {
        context.setState(
          withComparisonError(context.state().comparison, t('comparison', 'needsTwoPanes')),
        );
        context.redraw();
        return;
      }
      const leftPane = workspace.panesById[leftPaneId];
      const rightPane = workspace.panesById[rightPaneId];
      const leftRoot = leftPane?.tabsById[leftPane.activeTabId]?.location;
      const rightRoot = rightPane?.tabsById[rightPane.activeTabId]?.location;
      if (leftRoot === undefined || rightRoot === undefined) return;

      const previousId = context.state().comparison.comparisonId;
      if (previousId !== undefined) {
        void context
          .state()
          .client.cancelComparison(previousId)
          .catch(() => undefined);
      }

      void context
        .state()
        .client.startComparison({
          workspaceId: workspace.id,
          left: leftRoot,
          right: rightRoot,
          criteria,
          ...options,
        })
        .then((result) => {
          context.setState(
            withComparisonStarted({
              comparisonId: result.comparisonId,
              criteria,
              leftRoot,
              rightRoot,
              leftPaneId,
              rightPaneId,
            }),
          );
          context.redraw();
        })
        .catch((error: unknown) => {
          context.setState(
            withComparisonError(
              context.state().comparison,
              error instanceof Error ? error.message : t('comparison', 'unableToStart'),
            ),
          );
          context.redraw();
        });
    },

    cancelComparison(): void {
      const { comparisonId } = context.state().comparison;
      if (comparisonId === undefined) return;
      void context
        .state()
        .client.cancelComparison(comparisonId)
        .catch(() => undefined);
      context.setState(withComparisonCleared());
      context.redraw();
    },

    setDifferencesOnly(value: boolean): void {
      context.setState(withDifferencesOnly(context.state().comparison, value));
      context.redraw();
    },

    handleResultsBatch(
      comparisonId: string,
      entries: readonly ComparisonEntry[],
      isComplete: boolean,
      warningsCount: number,
    ): void {
      context.setState(
        withComparisonBatch(
          context.state().comparison,
          comparisonId,
          entries,
          isComplete,
          warningsCount,
        ),
      );
      context.redraw();
    },
  };
}
