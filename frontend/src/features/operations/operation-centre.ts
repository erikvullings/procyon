import m, { type Component } from 'mithril';

import { closeIcon } from '../../components/tabler-icons';
import {
  operationEntryErrorText,
  operationFailureText,
  operationResultText,
  operationUndoReasonText,
  t,
} from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type { Operation, OperationId, OperationKind, OperationState } from '../../models';
import {
  DEFAULT_ENTRY_FORMAT_SETTINGS,
  type EntryFormatSettings,
  formatEntrySize,
} from '../entry-formatting/entry-formatting';
import { InterruptedTransfers, type InterruptedTransfersAttrs } from './interrupted-transfers';
import type { OperationCentreState } from './operation-state';

/** A long job that is not a file operation (for example photo annotation), shown as a card. */
export interface BackgroundJob {
  readonly id: string;
  readonly title: string;
  readonly detail: string;
  /** A finished job waits here until it is dismissed; a running one can be cancelled. */
  readonly finished: boolean;
  /** Reopens the job's own window. */
  readonly onOpen?: () => void;
  readonly onCancel?: () => void;
  readonly onDismiss?: () => void;
  readonly paused?: boolean;
  /** Present when the job can be held and continued. */
  readonly onPause?: (paused: boolean) => void;
}

export interface OperationCentreAttrs {
  state: OperationCentreState;
  /** Background jobs listed above the file operations. */
  backgroundJobs?: readonly BackgroundJob[];
  onCancel: (operationId: OperationId) => void;
  onPause: (operationId: OperationId) => void;
  onResume: (operationId: OperationId) => void;
  onUndo?: (operationId: OperationId) => void;
  onDismiss: (operationId: OperationId) => void;
  hasDismissedOperations?: boolean;
  onShowAll?: () => void;
  onClose?: () => void;
  formatSettings?: EntryFormatSettings;
  /** Transfers a crash or restart interrupted, awaiting the user's decision (task 0300). */
  interrupted?: InterruptedTransfersAttrs;
}

function formatBytes(value: number, settings: EntryFormatSettings): string {
  return formatEntrySize({ kind: 'file', size: value }, settings);
}

/** Guards against `null` slipping through instead of an omitted optional field. */
function hasValue<T>(value: T | null | undefined): value is T {
  return value !== undefined && value !== null;
}

/** Below this age, a problem-free operation stays invisible rather than flashing a card that's
 * gone before it could be read or cancelled - only operations substantial enough to matter get
 * one. Failures and warnings always show immediately regardless of age. */
const MIN_VISIBLE_DURATION_MS = 2_000;

function isWorthShowing(operation: Operation): boolean {
  if (operation.state === 'failed' || operation.state === 'completedWithWarnings') return true;
  return Date.now() - Date.parse(operation.createdAt) >= MIN_VISIBLE_DURATION_MS;
}

function currentEntryName(operation: Operation): string | undefined {
  const uri = operation.progress.currentEntry?.location.uri;
  if (uri === undefined) return undefined;
  return entryNameFromUri(uri);
}

function displayUri(uri: string): string {
  try {
    return decodeURIComponent(uri);
  } catch {
    return uri;
  }
}

function failureRecovery(code: string): string {
  if (code === 'permissionDenied') {
    return t('operation', 'failureRecoveryPermissionDenied');
  }
  if (code === 'insufficientSpace') {
    return t('operation', 'failureRecoveryInsufficientSpace');
  }
  if (code === 'privilegeRequired') {
    return t('operation', 'failureRecoveryPrivilegeRequired');
  }
  if (code === 'linkCycle') {
    return t('operation', 'failureRecoveryLinkCycle');
  }
  return t('operation', 'failureRecovery');
}

/** The per-file verification report, folded away under the summary line. */
function verificationFiles(verification: Operation['verification']): m.Children {
  const files = verification?.files ?? [];
  if (files.length === 0) return undefined;
  const methods = {
    providerHash: 'verificationMethodProviderHash',
    readBack: 'verificationMethodReadBack',
    notVerified: 'verificationMethodNotVerified',
  } as const;
  const omitted = verification?.filesOmitted ?? 0;
  return m('details.fm-operation-verification.fm-operation-verification-files', [
    m('summary', t('operation', 'verificationFiles')),
    m('ul', [
      ...files.map((file) =>
        m(
          'li',
          { title: file.source.uri },
          `${entryNameFromUri(file.source.uri)}: ${t('operation', methods[file.method])}`,
        ),
      ),
      omitted > 0
        ? m('li', t('operation', 'verificationFilesOmitted', { count: omitted }))
        : undefined,
    ]),
  ]);
}

function entryNameFromUri(uri: string): string {
  const segment = uri.split('/').at(-1);
  return displayUri(segment ?? uri);
}

function operationTimestamp(operation: Operation): string {
  return operation.completedAt ?? operation.startedAt ?? operation.createdAt;
}

/** Search operations show a running match count instead of the current-entry filename - the
 * filename being scanned right now is rarely the interesting bit (and looks like a bug report
 * of its own when it lands on some unrelated file deep in `node_modules`), whereas "N files
 * found" directly answers "is this working / how many results so far". */
function searchProgressSummary(operation: Operation): string {
  return t('operation', 'filesFoundRunning', operation.progress.completedItems);
}

/** Directory comparisons never transfer bytes, so - like search - they show a running compared
 * count instead of byte/rate progress. */
function compareProgressSummary(operation: Operation): string {
  return t('operation', 'entriesComparedRunning', operation.progress.completedItems);
}

function operationResult(operation: Operation): string | undefined {
  return operation.result === undefined ? undefined : operationResultText(operation.result);
}

function operationUndoReason(operation: Operation): string | undefined {
  const { undo } = operation;
  return undo?.reason === undefined
    ? undefined
    : operationUndoReasonText(undo.reason, undo.reasonCode);
}

function cancelledResult(operation: Operation, formatSettings: EntryFormatSettings): string {
  const { completedItems, totalItems, completedBytes, totalBytes } = operation.progress;
  const items = `${completedItems}${hasValue(totalItems) ? ` / ${totalItems}` : ''}`;
  if (operation.kind === 'search') {
    return operationResult(operation) ?? t('operation', 'cancelledSearch', { items });
  }
  if (operation.kind === 'compare') {
    return operationResult(operation) ?? t('operation', 'cancelledCompare', { items });
  }
  const bytes = `${formatBytes(completedBytes, formatSettings)}${
    hasValue(totalBytes) ? ` / ${formatBytes(totalBytes, formatSettings)}` : ''
  }`;
  return operationResult(operation) ?? t('operation', 'cancelledItems', { items, bytes });
}

function operationStateSymbol(state: OperationState): string {
  switch (state) {
    case 'completed':
      return '✓';
    case 'completedWithWarnings':
      return '⚠';
    case 'failed':
    case 'cancelled':
      return '×';
    case 'interrupted':
      return '!';
    case 'paused':
      return 'Ⅱ';
    case 'running':
      return '▶';
    case 'cancelling':
      return '■';
    case 'queued':
    case 'planning':
    case 'waitingForConflictResolution':
      return '…';
  }
}

export function operationKindLabel(kind: OperationKind | null | undefined): string {
  switch (kind) {
    case 'createArchive':
      return t('operation', 'kindCreateArchive');
    case 'moveToArchive':
      return t('operation', 'kindMoveToArchive');
    case 'createDirectory':
      return t('operation', 'kindCreateDirectory');
    case 'createFile':
      return t('operation', 'kindCreateFile');
    case 'createLink':
      return t('operation', 'kindCreateLink');
    case 'rename':
      return t('operation', 'kindRename');
    case 'copy':
      return t('operation', 'kindCopy');
    case 'move':
      return t('operation', 'kindMove');
    case 'duplicate':
      return t('operation', 'kindDuplicate');
    case 'trash':
      return t('operation', 'kindTrash');
    case 'delete':
      return t('operation', 'kindDelete');
    case 'undo':
      return t('operation', 'kindUndo');
    case 'editImageMetadata':
      return t('operation', 'kindEditImageMetadata');
    case 'compressComics':
      return t('operation', 'kindCompressComics');
    case 'writeBackPhotoAnnotations':
      return t('operation', 'kindWriteBackPhotoAnnotations');
    case 'cullPhotos':
      return t('operation', 'kindCullPhotos');
    case 'splitFile':
      return t('operation', 'kindSplitFile');
    case 'combineFiles':
      return t('operation', 'kindCombineFiles');
    case 'changeAttributes':
      return t('operation', 'kindChangeAttributes');
    case 'editAudioTags':
      return t('operation', 'kindEditAudioTags');
    case 'lanSend':
      return t('operation', 'kindLanSend');
    case 'lanReceive':
      return t('operation', 'kindLanReceive');
    case 'editPdf':
      return t('operation', 'kindEditPdf');
    case 'transformImages':
      return t('operation', 'kindTransformImages');
    case 'transformGeo':
      return t('operation', 'kindTransformGeo');
    case 'gitCommit':
      return t('operation', 'kindGitCommit');
    case 'gitPull':
      return t('operation', 'kindGitPull');
    case 'gitPush':
      return t('operation', 'kindGitPush');
    case 'search':
      return t('operation', 'kindSearch');
    case 'compare':
      return t('operation', 'kindCompare');
    default:
      return t('operation', 'kindGeneric');
  }
}

function operationStateLabel(state: OperationState): string {
  switch (state) {
    case 'queued':
      return t('operation', 'stateQueued');
    case 'planning':
      return t('operation', 'statePlanning');
    case 'running':
      return t('operation', 'stateRunning');
    case 'paused':
      return t('operation', 'statePaused');
    case 'waitingForConflictResolution':
      return t('operation', 'stateWaitingForConflict');
    case 'cancelling':
      return t('operation', 'stateCancelling');
    case 'cancelled':
      return t('operation', 'stateCancelled');
    case 'completed':
      return t('operation', 'stateCompleted');
    case 'completedWithWarnings':
      return t('operation', 'stateCompletedWithWarnings');
    case 'failed':
      return t('operation', 'stateFailed');
    case 'interrupted':
      return t('operation', 'stateInterrupted');
  }
}

function button(label: string, action: string, onclick?: () => void, unavailableReason?: string) {
  return m(
    'button',
    {
      type: 'button',
      'data-action': action,
      onclick,
      disabled: onclick === undefined,
      title: unavailableReason,
      'aria-label': unavailableReason === undefined ? undefined : `${label}: ${unavailableReason}`,
    },
    label,
  );
}

export function itemProgressSummary(operation: Operation): string {
  const { completedItems, totalItems } = operation.progress;
  const completedSuccessfully =
    operation.state === 'completed' || operation.state === 'completedWithWarnings';
  const count = hasValue(totalItems) ? totalItems : completedItems;
  const displayedCount =
    completedSuccessfully || !hasValue(totalItems)
      ? String(count)
      : `${completedItems} / ${totalItems}`;
  return t('operation', 'itemsProgress', count).replace(String(count), displayedCount);
}

function estimatedTimeRemaining(operation: Operation): string | undefined {
  const { completedBytes, totalBytes, bytesPerSecond } = operation.progress;
  if (
    operation.kind === 'delete' ||
    operation.state !== 'running' ||
    !hasValue(totalBytes) ||
    !hasValue(bytesPerSecond) ||
    bytesPerSecond <= 0 ||
    completedBytes >= totalBytes
  ) {
    return undefined;
  }
  const totalSeconds = Math.ceil((totalBytes - completedBytes) / bytesPerSecond);
  if (!Number.isFinite(totalSeconds)) return undefined;
  const hours = Math.floor(totalSeconds / 3_600);
  const minutes = Math.floor((totalSeconds % 3_600) / 60);
  const seconds = totalSeconds % 60;
  const duration =
    hours > 0
      ? `${hours}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`
      : `${minutes}:${String(seconds).padStart(2, '0')}`;
  return t('operation', 'eta', { duration });
}

/** Compact event-driven queue shown below the workspace panes. */
export const OperationCentre: Component<OperationCentreAttrs> = {
  view: ({ attrs }) => {
    const operations = Object.values(attrs.state.byId)
      .filter((operation): operation is Operation => operation !== undefined)
      // A dedicated modal (PermanentDeleteDialog/ConflictDialog) already prompts for these -
      // duplicating that as a background card here is redundant.
      .filter((operation) => operation.state !== 'waitingForConflictResolution')
      .filter(isWorthShowing)
      .sort((left, right) => right.createdAt.localeCompare(left.createdAt));
    const formatSettings = attrs.formatSettings ?? DEFAULT_ENTRY_FORMAT_SETTINGS;
    const jobs = attrs.backgroundJobs ?? [];
    return m('.fm-operation-centre', { 'aria-label': t('operation', 'centre') }, [
      attrs.interrupted === undefined ? undefined : m(InterruptedTransfers, attrs.interrupted),
      m('.fm-operation-list', [
        ...jobs.map((job) =>
          m(
            'article.fm-operation.fm-background-job',
            { 'data-job-id': job.id, 'data-finished': String(job.finished) },
            [
              m('.fm-operation-summary', m('strong', job.title)),
              m('p.fm-operation-detail', job.detail),
              m('.fm-operation-controls', [
                job.onOpen === undefined
                  ? undefined
                  : button(t('photoAnnotation', 'jobOpen'), 'open', job.onOpen),
                job.finished || job.onPause === undefined
                  ? undefined
                  : job.paused === true
                    ? button(t('button', 'resume'), 'resume', () => job.onPause?.(false))
                    : button(t('button', 'pause'), 'pause', () => job.onPause?.(true)),
                job.finished
                  ? button(t('button', 'dismiss'), 'dismiss', job.onDismiss)
                  : button(t('button', 'cancel'), 'cancel', job.onCancel),
              ]),
            ],
          ),
        ),
        operations.length === 0 && jobs.length === 0
          ? m('p.fm-operation-empty', t('operation', 'empty'))
          : operations.map((operation) => {
              const progress = operation.progress;
              const failure = attrs.state.failuresById[operation.id];
              const warnings = operation.errors ?? [];
              const isSearch = operation.kind === 'search';
              const isCompare = operation.kind === 'compare';
              const hidesByteProgress = isSearch || isCompare;
              const terminal =
                operation.state === 'completed' ||
                operation.state === 'completedWithWarnings' ||
                operation.state === 'failed' ||
                operation.state === 'cancelled' ||
                operation.state === 'interrupted';
              const completedSuccessfully =
                operation.state === 'completed' || operation.state === 'completedWithWarnings';
              const eta = estimatedTimeRemaining(operation);
              return m(
                'article.fm-operation',
                { 'data-operation-id': operation.id, 'data-state': operation.state, tabindex: -1 },
                [
                  m('.fm-operation-summary', [
                    m('strong', [
                      operationKindLabel(operation.kind),
                      operation.origin === undefined
                        ? undefined
                        : m('span.fm-operation-origin', ` · ${operation.origin}`),
                      m(
                        'span.fm-operation-state',
                        {
                          'aria-label': operationStateLabel(operation.state),
                          title: operationStateLabel(operation.state),
                        },
                        operationStateSymbol(operation.state),
                      ),
                    ]),
                    operation.queuePosition === undefined
                      ? undefined
                      : m(
                          'span',
                          t('operation', 'queuePosition', { position: operation.queuePosition }),
                        ),
                    isSearch && operation.state === 'running'
                      ? m('span', searchProgressSummary(operation))
                      : undefined,
                    isCompare && operation.state === 'running'
                      ? m('span', compareProgressSummary(operation))
                      : undefined,
                    !terminal && !hidesByteProgress && currentEntryName(operation) !== undefined
                      ? m('span', currentEntryName(operation))
                      : undefined,
                    hidesByteProgress ? undefined : m('span', itemProgressSummary(operation)),
                    hidesByteProgress
                      ? undefined
                      : m(
                          'span',
                          completedSuccessfully
                            ? formatBytes(
                                hasValue(progress.totalBytes)
                                  ? progress.totalBytes
                                  : progress.completedBytes,
                                formatSettings,
                              )
                            : `${formatBytes(progress.completedBytes, formatSettings)}${
                                hasValue(progress.totalBytes)
                                  ? ` / ${formatBytes(progress.totalBytes, formatSettings)}`
                                  : ''
                              }`,
                        ),
                    !terminal &&
                    operation.kind !== 'delete' &&
                    hasValue(progress.bytesPerSecond) &&
                    !hidesByteProgress
                      ? m('span', `${formatBytes(progress.bytesPerSecond, formatSettings)}/s`)
                      : undefined,
                    m(
                      'time.fm-operation-timestamp',
                      { dateTime: operationTimestamp(operation) },
                      formatDateTime(operationTimestamp(operation)),
                    ),
                  ]),
                  operation.sources.length === 0
                    ? undefined
                    : m('details.fm-operation-sources', [
                        m(
                          'summary.fm-operation-source-summary',
                          { 'aria-label': t('operation', 'toggleFileList') },
                          m(
                            'span.fm-operation-source-preview',
                            operation.sources
                              .map((source) => entryNameFromUri(source.location.uri))
                              .join(', '),
                          ),
                        ),
                        m(
                          'ul',
                          operation.sources.map((source) =>
                            m(
                              'li',
                              { title: displayUri(source.location.uri) },
                              entryNameFromUri(source.location.uri),
                            ),
                          ),
                        ),
                      ]),
                  !terminal && hasValue(progress.totalBytes)
                    ? m('progress', {
                        value: progress.completedBytes,
                        max: Math.max(progress.totalBytes, 1),
                        'aria-label': t('operation', 'progress', {
                          kind: operationKindLabel(operation.kind),
                        }),
                      })
                    : undefined,
                  terminal &&
                  operation.state !== 'completed' &&
                  operation.state !== 'completedWithWarnings'
                    ? operation.state === 'cancelled'
                      ? m('.fm-operation-result', cancelledResult(operation, formatSettings))
                      : undefined
                    : undefined,
                  operation.verification === undefined ||
                  operation.verification.verified +
                    operation.verification.mismatched +
                    operation.verification.notVerified ===
                    0
                    ? undefined
                    : m(
                        'p.fm-operation-verification',
                        {
                          class:
                            operation.verification.mismatched > 0
                              ? 'fm-operation-verification-mismatch'
                              : undefined,
                        },
                        [
                          t('operation', 'verificationSummary', {
                            verified: operation.verification.verified,
                            mismatched: operation.verification.mismatched,
                            notVerified: operation.verification.notVerified,
                          }),
                          (operation.verification.verifiedByProviderHash ?? 0) > 0
                            ? ` ${t('operation', 'verificationByProviderHash', {
                                count: operation.verification.verifiedByProviderHash ?? 0,
                              })}`
                            : undefined,
                        ],
                      ),
                  verificationFiles(operation.verification),
                  operation.state !== 'completedWithWarnings' || warnings.length === 0
                    ? undefined
                    : m('.fm-operation-warning', [
                        m('details', [
                          m(
                            'summary',
                            warnings.length === 1
                              ? t('operation', 'showWarning')
                              : t('operation', 'showWarnings'),
                          ),
                          m(
                            'ul',
                            warnings.map((warning) =>
                              m(
                                'li',
                                `${entryNameFromUri(warning.entry.location.uri)}: ${operationEntryErrorText(warning)}`,
                              ),
                            ),
                          ),
                        ]),
                      ]),
                  failure === undefined
                    ? undefined
                    : // Announced by the app's live region; a second alert here would repeat it.
                      m('.fm-operation-failure', [
                        m('strong.fm-operation-failure-message', operationFailureText(failure)),
                        m('dl.fm-operation-failure-context', [
                          operation.sources.length === 0
                            ? undefined
                            : [
                                m('dt', t('operation', 'source')),
                                m(
                                  'dd',
                                  operation.sources
                                    .map((source) => displayUri(source.location.uri))
                                    .join(', '),
                                ),
                              ],
                          operation.destination === undefined
                            ? undefined
                            : [
                                m('dt', t('operation', 'destination')),
                                m('dd', displayUri(operation.destination.uri)),
                              ],
                        ]),
                        m('p.fm-operation-failure-recovery', failureRecovery(failure.code)),
                        m('details', [
                          m('summary', t('button', 'details')),
                          m(
                            'pre',
                            JSON.stringify(failure.details ?? { code: failure.code }, null, 2),
                          ),
                        ]),
                      ]),
                  m('.fm-operation-controls', [
                    terminal
                      ? button(t('button', 'dismiss'), 'dismiss', () =>
                          attrs.onDismiss(operation.id),
                        )
                      : undefined,
                    terminal
                      ? operation.undo?.available === true
                        ? button(t('button', 'undo'), 'undo', () => attrs.onUndo?.(operation.id))
                        : button(
                            t('button', 'undo'),
                            'undo',
                            undefined,
                            operationUndoReason(operation) ?? t('operation', 'undoUnavailable'),
                          )
                      : undefined,
                    operation.state === 'queued' ||
                    operation.state === 'planning' ||
                    operation.state === 'running'
                      ? button(t('button', 'cancel'), 'cancel', () => attrs.onCancel(operation.id))
                      : undefined,
                    operation.state === 'running'
                      ? button(t('button', 'pause'), 'pause', () => attrs.onPause(operation.id))
                      : undefined,
                    operation.state === 'paused'
                      ? button(t('button', 'resume'), 'resume', () => attrs.onResume(operation.id))
                      : undefined,
                    eta === undefined ? undefined : m('span.fm-operation-eta', eta),
                  ]),
                ],
              );
            }),
      ]),
      attrs.onClose === undefined
        ? undefined
        : m(
            'button.fm-operation-centre-close',
            {
              type: 'button',
              'aria-label': t('shell', 'hideOperationCentre'),
              title: t('shell', 'hideOperationCentre'),
              onclick: attrs.onClose,
            },
            closeIcon({ size: 13 }),
          ),
      m(
        'button.fm-operation-centre-show-all',
        operations.length > 0
          ? {
              type: 'button',
              onclick: () => {
                for (const operation of operations) attrs.onDismiss(operation.id);
              },
            }
          : {
              type: 'button',
              onclick: attrs.onShowAll,
              disabled: attrs.hasDismissedOperations !== true || attrs.onShowAll === undefined,
            },
        operations.length > 0 ? t('operation', 'dismissAll') : t('operation', 'showAll'),
      ),
    ]);
  },
};
