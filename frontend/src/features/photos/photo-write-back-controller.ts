import type { PhotosClient } from '../../api/client/photos-client';
import { errorText } from '../../i18n';
import type { Location } from '../../models';
import {
  canStartWriteBack,
  INITIAL_PHOTO_WRITE_BACK_STATE,
  type PhotoWriteBackFormOptions,
  type PhotoWriteBackState,
} from './photo-write-back-state';

/** Pause after the last option change before the preview is asked for again. */
export const WRITE_BACK_PREVIEW_DEBOUNCE_MS = 250;

export interface PhotoWriteBackControllerContext {
  client(): Pick<PhotosClient, 'previewPhotoWriteBack' | 'startPhotoWriteBack'>;
  state(): PhotoWriteBackState;
  setState(state: PhotoWriteBackState): void;
  redraw(): void;
}

export interface PhotoWriteBackController {
  /** Opens the dialog for exactly these photos and previews with the default options. */
  open(photos: readonly Location[]): Promise<void>;
  /** Changes options; the preview is asked for again after a short pause. */
  setOptions(change: Partial<PhotoWriteBackFormOptions>): void;
  /** Writes back the previewed photos as an operation (the operations centre shows progress). */
  start(): Promise<void>;
  close(): void;
  dispose(): void;
}

export function createPhotoWriteBackController(
  context: PhotoWriteBackControllerContext,
): PhotoWriteBackController {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let inflight: AbortController | undefined;

  function patch(change: Partial<PhotoWriteBackState>): void {
    context.setState({ ...context.state(), ...change });
    context.redraw();
  }

  /** Drops a waiting debounce and aborts a preview that is still running. */
  function cancelPending(): void {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    inflight?.abort();
    inflight = undefined;
  }

  async function preview(): Promise<void> {
    cancelPending();
    const controller = new AbortController();
    inflight = controller;
    const { photos, options } = context.state();
    patch({ previewing: true, error: undefined });
    try {
      const result = await context
        .client()
        .previewPhotoWriteBack(photos, options, controller.signal);
      if (controller.signal.aborted) return;
      patch({ preview: result, previewing: false });
    } catch (error: unknown) {
      if (controller.signal.aborted) return;
      patch({ preview: undefined, previewing: false, error: errorText(error) });
    } finally {
      if (inflight === controller) inflight = undefined;
    }
  }

  return {
    async open(photos) {
      cancelPending();
      context.setState({ ...INITIAL_PHOTO_WRITE_BACK_STATE, phase: 'open', photos });
      context.redraw();
      await preview();
    },

    setOptions(change) {
      const state = context.state();
      if (state.phase !== 'open') return;
      cancelPending();
      // A new target starts without an acknowledgement given for another one.
      const acknowledgement =
        change.target !== undefined && change.target !== state.options.target
          ? { acceptEmbeddedWarning: false }
          : {};
      patch({
        options: { ...state.options, ...acknowledgement, ...change },
        previewing: true,
      });
      timer = setTimeout(() => void preview(), WRITE_BACK_PREVIEW_DEBOUNCE_MS);
    },

    async start() {
      const state = context.state();
      if (!canStartWriteBack(state)) return;
      cancelPending();
      patch({ phase: 'starting', error: undefined });
      try {
        const result = await context.client().startPhotoWriteBack(state.photos, state.options);
        patch({
          phase: 'started',
          leftOut: result.leftOut,
          started: state.photos.length - result.leftOut.length,
        });
      } catch (error: unknown) {
        patch({ phase: 'open', error: errorText(error) });
      }
    },

    close() {
      cancelPending();
      context.setState(INITIAL_PHOTO_WRITE_BACK_STATE);
      context.redraw();
    },

    dispose() {
      cancelPending();
    },
  };
}
