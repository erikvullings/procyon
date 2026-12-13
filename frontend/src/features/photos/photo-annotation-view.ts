import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { t } from '../../i18n';
import type { PhotoUnavailableStage } from '../../models';
import {
  formatDuration,
  importedAndGenerated,
  type PhotoAnnotationState,
  unavailableReasonKey,
} from './photo-annotation-state';

export interface PhotoAnnotationViewAttrs {
  readonly state: PhotoAnnotationState;
  readonly onConfirm: () => void;
  readonly onToggleCaptions?: (captions: boolean) => void;
  readonly onCancel: () => void;
  readonly onClose: () => void;
  readonly onDeleteOrphans?: () => void;
}

function decoded(uri: string): string {
  try {
    return decodeURIComponent(uri);
  } catch {
    return uri;
  }
}

function unavailableNotice(stages: readonly PhotoUnavailableStage[]) {
  if (stages.length === 0) return undefined;
  return m(
    'ul.photo-annotation__unavailable',
    { role: 'status' },
    stages.map((stage) =>
      m('li', { key: stage.stage }, [
        m('strong', `${stage.stage}: `),
        t('photoAnnotation', unavailableReasonKey(stage)),
        unavailableReasonKey(stage) === 'otherReason' && stage.detail
          ? ` (${stage.detail})`
          : undefined,
      ]),
    ),
  );
}

function captionsOption(
  state: PhotoAnnotationState,
  onToggle: ((captions: boolean) => void) | undefined,
) {
  if (onToggle === undefined) return undefined;
  return m('.photo-annotation__captions-option', [
    tickBox({
      checked: state.captions,
      disabled: state.phase !== 'confirm',
      onToggle,
      label: t('photoAnnotation', 'captionsOption'),
    }),
    m('small.photo-annotation__captions-hint', t('photoAnnotation', 'captionsHint')),
  ]);
}

/** Vision-model stages are not announced up front: the job reports them only when they fail. */
function withoutVisionStages(stages: readonly PhotoUnavailableStage[]): PhotoUnavailableStage[] {
  return stages.filter((stage) => unavailableReasonKey(stage) !== 'needsVisionModel');
}

function estimateBlock(state: PhotoAnnotationState) {
  const estimate = state.estimate;
  if (estimate === undefined) return undefined;
  const eta = formatDuration(estimate.estimatedSeconds);
  return m('.photo-annotation__estimate', [
    m(
      'p',
      t('photoAnnotation', 'estimateSummary', {
        photos: estimate.photos,
        pending: estimate.pending,
        folders: estimate.folders,
      }),
    ),
    estimate.truncated ? m('p', t('photoAnnotation', 'estimateTruncated')) : undefined,
    eta === ''
      ? m('p', t('photoAnnotation', 'estimateUnknown'))
      : m('p', t('photoAnnotation', 'estimateTime', { time: eta })),
    unavailableNotice(withoutVisionStages(estimate.unavailableStages)),
  ]);
}

function progressBlock(state: PhotoAnnotationState) {
  const progress = state.progress;
  if (progress === undefined) return m('p', t('photoAnnotation', 'starting'));
  const { imported, generated } = importedAndGenerated(progress);
  const rate = progress.photosPerHour;
  const eta = formatDuration(progress.estimatedRemainingSeconds);
  // While captions run, the bar measures them: the walk is finished and the captions are the work.
  const captioning = progress.captionsTotal > 0;
  const captionsDone = Math.max(progress.captionsTotal - progress.captionsPending, 0);
  return m('.photo-annotation__progress', [
    captioning
      ? m('progress', { max: progress.captionsTotal, value: captionsDone })
      : m('progress', { max: Math.max(progress.discovered, 1), value: progress.processed }),
    captioning
      ? m(
          'p.photo-annotation__caption-progress',
          t('photoAnnotation', 'captionsDone', {
            done: captionsDone,
            total: progress.captionsTotal,
          }),
        )
      : m(
          'p',
          t('photoAnnotation', 'progress', {
            processed: progress.processed,
            discovered: progress.discovered,
          }),
        ),
    m('p.photo-annotation__counts', [
      m('span.photo-annotation__imported', t('photoAnnotation', 'imported', { count: imported })),
      ' · ',
      m(
        'span.photo-annotation__generated',
        t('photoAnnotation', 'generated', { count: generated }),
      ),
      ' · ',
      t('photoAnnotation', 'failed', { count: progress.failed }),
    ]),
    rate === null || rate === undefined
      ? undefined
      : m('p', t('photoAnnotation', 'rate', { rate: Math.round(rate) })),
    eta === '' || progress.status !== 'running'
      ? undefined
      : m('p', t('photoAnnotation', 'remaining', { time: eta })),
    progress.captionsPending > 0
      ? m(
          'p.photo-annotation__captions',
          t('photoAnnotation', 'captionsPending', { count: progress.captionsPending }),
        )
      : undefined,
    unavailableNotice(withoutVisionStages(progress.unavailableStages)),
    progress.unavailableStages.some((stage) => unavailableReasonKey(stage) === 'needsVisionModel')
      ? m(
          'p.photo-annotation__vision-hint',
          { role: 'alert' },
          t('photoAnnotation', 'needsVisionHint'),
        )
      : undefined,
  ]);
}

function failuresBlock(state: PhotoAnnotationState) {
  if (state.failures.length === 0) return undefined;
  return m('section.photo-annotation__failures', [
    m('h3', t('photoAnnotation', 'failures', { count: state.failuresTotal })),
    m(
      'ul',
      state.failures.map((failure) =>
        m('li', { key: `${failure.location.uri}|${failure.stage ?? ''}` }, [
          m(
            'span.photo-annotation__path',
            { title: failure.location.uri },
            decoded(failure.location.uri),
          ),
          ` — ${failure.stage ?? ''} ${failure.message}`,
        ]),
      ),
    ),
  ]);
}

const SHOWN_ORPHANS = 50;

function orphansBlock(state: PhotoAnnotationState, onDelete: (() => void) | undefined) {
  if (state.error !== undefined && state.orphans.length === 0) return undefined;
  if (state.orphans.length === 0) return m('p', t('photoAnnotation', 'orphansNone'));
  const shown = state.orphans.slice(0, SHOWN_ORPHANS);
  const hidden = state.orphansTotal - shown.length;
  return m('section.photo-annotation__orphans', [
    m('p', t('photoAnnotation', 'orphansIntro')),
    m(
      'ul',
      shown.map((location) =>
        m('li', { key: location.uri }, m('span.photo-annotation__path', decoded(location.uri))),
      ),
    ),
    hidden > 0 ? m('p', t('photoAnnotation', 'orphansMore', { n: hidden })) : undefined,
    onDelete === undefined
      ? undefined
      : m(
          'button.photo-annotation__delete-orphans',
          { type: 'button', onclick: () => onDelete() },
          t('photoAnnotation', 'orphansDelete', { count: state.orphansTotal }),
        ),
  ]);
}

/** The "Annotate photos in this folder…" window (task 0425). Closing it does not stop a running job:
 * the operation centre card reopens it. */
export const PhotoAnnotationView: FactoryComponent<PhotoAnnotationViewAttrs> = () => ({
  view: ({ attrs }) => {
    const { state } = attrs;
    const running = state.phase === 'running';
    const title = t('photoAnnotation', state.phase === 'orphans' ? 'orphansTitle' : 'title');
    return m(LazyModalPanel, {
      className: 'fm-dense-modal photo-annotation-modal',
      title,
      role: 'dialog',
      isOpen: state.visible,
      closeOnEsc: true,
      onToggle: (open: boolean) => {
        if (!open) attrs.onClose();
      },
      ...(running
        ? {
            buttons: [
              {
                label: t('photoAnnotation', 'cancel'),
                className: state.cancelRequested
                  ? 'photo-annotation__cancel is-disabled'
                  : 'photo-annotation__cancel',
                onclick: () => {
                  if (!state.cancelRequested) attrs.onCancel();
                },
              },
              {
                label: t('photoAnnotation', 'runInBackground'),
                className: 'photo-annotation__background',
                // Closing keeps the job running; its card in the operation centre reopens it.
                onclick: () => attrs.onClose(),
              },
            ],
          }
        : state.phase === 'confirm'
          ? {
              buttons: [
                {
                  label: t('button', 'cancel'),
                  className: 'photo-annotation__cancel-start',
                  onclick: () => attrs.onClose(),
                },
                ...(state.estimate === undefined
                  ? []
                  : [
                      {
                        label: t('photoAnnotation', 'start'),
                        className: 'photo-annotation__start',
                        onclick: () => attrs.onConfirm(),
                      },
                    ]),
              ],
            }
          : state.phase === 'finished'
            ? {
                buttons: [
                  {
                    label: t('photoAnnotation', 'done'),
                    className: 'photo-annotation__done',
                    onclick: () => attrs.onClose(),
                  },
                ],
              }
            : {}),
      content: m('section.photo-annotation', { 'aria-label': title }, [
        state.root === undefined
          ? undefined
          : m('p.photo-annotation__root', { title: state.root.uri }, decoded(state.root.uri)),
        running
          ? m('p.photo-annotation__keep-running', t('photoAnnotation', 'keepRunningHint'))
          : undefined,
        state.error === undefined
          ? undefined
          : m('p.photo-annotation__error', { role: 'alert' }, state.error),
        state.phase === 'orphans' ? orphansBlock(state, attrs.onDeleteOrphans) : undefined,
        state.phase === 'estimating' ? m('p', t('photoAnnotation', 'estimating')) : undefined,
        state.phase === 'confirm' || state.phase === 'estimating'
          ? captionsOption(state, attrs.onToggleCaptions)
          : undefined,
        state.phase === 'confirm' ? m('div', [estimateBlock(state)]) : undefined,
        state.phase === 'running' || state.phase === 'finished' ? progressBlock(state) : undefined,
        state.phase === 'finished' && state.progress?.status === 'cancelled'
          ? m('p', t('photoAnnotation', 'cancelled'))
          : undefined,
        failuresBlock(state),
      ]),
    });
  },
});
