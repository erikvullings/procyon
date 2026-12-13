import { t } from '../../i18n';
import type { BackgroundJob } from '../operations/operation-centre';
import type { PhotoAnnotationState } from './photo-annotation-state';

export interface PhotoJobCardHandlers {
  readonly onOpen: () => void;
  readonly onCancel: () => void;
  readonly onDismiss: () => void;
}

/** The folder's last name, decoded, for the card title. */
function folderName(uri: string): string {
  let decoded = uri;
  try {
    decoded = decodeURIComponent(uri);
  } catch {
    // Keep the raw form when it is not valid percent-encoding.
  }
  return (
    decoded
      .split('/')
      .filter((part) => part !== '')
      .pop() ?? decoded
  );
}

/**
 * The operation centre card for a photo annotation job that is running or finished (task 0425).
 * `undefined` when there is no job to show.
 */
export function photoJobCard(
  state: PhotoAnnotationState,
  handlers: PhotoJobCardHandlers,
): BackgroundJob | undefined {
  if (state.root === undefined) return undefined;
  if (state.phase !== 'running' && state.phase !== 'finished') return undefined;
  const finished = state.phase === 'finished';
  const progress = state.progress;
  let detail: string;
  if (progress === undefined) {
    detail = state.error ?? t('photoAnnotation', 'starting');
  } else if (finished && progress.status === 'cancelled') {
    detail = t('photoAnnotation', 'cancelled');
  } else if (progress.captionsTotal > 0) {
    detail = t('photoAnnotation', 'captionsDone', {
      done: Math.max(progress.captionsTotal - progress.captionsPending, 0),
      total: progress.captionsTotal,
    });
  } else {
    detail = t('photoAnnotation', 'progress', {
      processed: progress.processed,
      discovered: progress.discovered,
    });
  }
  return {
    id: 'photo-annotation',
    title: `${t('photoAnnotation', 'title')}: ${folderName(state.root.uri)}`,
    detail,
    finished,
    onOpen: handlers.onOpen,
    ...(finished ? { onDismiss: handlers.onDismiss } : { onCancel: handlers.onCancel }),
  };
}
