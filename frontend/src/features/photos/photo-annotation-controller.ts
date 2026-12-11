import type { PhotosClient } from '../../api/client/photos-client';
import { errorText } from '../../i18n';
import type { Location } from '../../models';
import {
  INITIAL_PHOTO_ANNOTATION_STATE,
  type PhotoAnnotationState,
} from './photo-annotation-state';

const POLL_INTERVAL_MS = 1000;
const FAILURE_PAGE = 100;
const ORPHAN_PAGE = 500;

export interface PhotoAnnotationControllerContext {
  client(): Pick<
    PhotosClient,
    | 'estimatePhotoJob'
    | 'startPhotoJob'
    | 'getPhotoJob'
    | 'getPhotoJobFailures'
    | 'cancelPhotoJob'
    | 'getPhotoOrphans'
  >;
  /** Starts the normal, confirmed delete job for these sidecars. */
  deleteSidecars(locations: readonly Location[]): Promise<unknown>;
  state(): PhotoAnnotationState;
  setState(state: PhotoAnnotationState): void;
  redraw(): void;
}

export interface PhotoAnnotationController {
  /** Sizes the folder with a dry listing; the person then confirms or closes. */
  open(root: Location): Promise<void>;
  /** Lists the sidecars below `root` whose photo is gone; nothing is deleted yet. */
  openOrphans(root: Location): Promise<void>;
  /** Deletes the listed sidecars through a normal delete job, which asks for confirmation. */
  deleteOrphans(): Promise<void>;
  /** Turns captions on or off while confirming; sizes the run again, as captions change it. */
  setCaptions(captions: boolean): Promise<void>;
  /** Starts the job after the estimate was shown. */
  confirm(): Promise<void>;
  cancel(): Promise<void>;
  close(): void;
  dispose(): void;
}

export function createPhotoAnnotationController(
  context: PhotoAnnotationControllerContext,
): PhotoAnnotationController {
  let generation = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function patch(change: Partial<PhotoAnnotationState>): void {
    context.setState({ ...context.state(), ...change });
    context.redraw();
  }

  function stop(): void {
    generation += 1;
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  }

  async function estimate(root: Location, captions: boolean, token: number): Promise<void> {
    try {
      const result = await context.client().estimatePhotoJob(root, { captions });
      if (token === generation) patch({ estimate: result, phase: 'confirm' });
    } catch (error: unknown) {
      if (token === generation) patch({ error: errorText(error), phase: 'confirm' });
    }
  }

  async function poll(jobId: string, token: number): Promise<void> {
    try {
      const client = context.client();
      const progress = await client.getPhotoJob(jobId);
      if (token !== generation) return;
      const finished = progress.status !== 'running';
      const page =
        progress.failed > 0
          ? await client.getPhotoJobFailures(jobId, { offset: 0, limit: FAILURE_PAGE })
          : undefined;
      if (token !== generation) return;
      patch({
        progress,
        phase: finished ? 'finished' : 'running',
        failures: page?.failures ?? [],
        failuresTotal: page?.total ?? 0,
      });
      if (!finished) timer = setTimeout(() => void poll(jobId, token), POLL_INTERVAL_MS);
    } catch (error: unknown) {
      if (token === generation) patch({ error: errorText(error), phase: 'finished' });
    }
  }

  return {
    async open(root) {
      stop();
      const token = generation;
      context.setState({ ...INITIAL_PHOTO_ANNOTATION_STATE, phase: 'estimating', root });
      context.redraw();
      await estimate(root, false, token);
    },

    async setCaptions(captions) {
      const { root, phase } = context.state();
      if (root === undefined || phase !== 'confirm') return;
      stop();
      const token = generation;
      patch({ captions, estimate: undefined, error: undefined, phase: 'estimating' });
      await estimate(root, captions, token);
    },

    async openOrphans(root) {
      stop();
      const token = generation;
      context.setState({ ...INITIAL_PHOTO_ANNOTATION_STATE, phase: 'orphans', root });
      context.redraw();
      try {
        const page = await context.client().getPhotoOrphans(root, { limit: ORPHAN_PAGE });
        if (token === generation) patch({ orphans: page.orphans, orphansTotal: page.total });
      } catch (error: unknown) {
        if (token === generation) patch({ error: errorText(error) });
      }
    },

    async deleteOrphans() {
      const { orphans, root, phase } = context.state();
      if (phase !== 'orphans' || root === undefined || orphans.length === 0) return;
      try {
        await context.deleteSidecars(orphans);
        // Whatever the person confirmed is gone by the next listing; show what is left.
        await this.openOrphans(root);
      } catch (error: unknown) {
        patch({ error: errorText(error) });
      }
    },

    async confirm() {
      const { root, phase, captions } = context.state();
      if (root === undefined || phase !== 'confirm') return;
      stop();
      const token = generation;
      patch({ phase: 'running', error: undefined });
      try {
        const jobId = await context.client().startPhotoJob(root, { captions });
        if (token !== generation) return;
        patch({ jobId });
        await poll(jobId, token);
      } catch (error: unknown) {
        if (token === generation) patch({ error: errorText(error), phase: 'confirm' });
      }
    },

    async cancel() {
      const { jobId } = context.state();
      if (jobId === undefined) return;
      try {
        await context.client().cancelPhotoJob(jobId);
      } catch (error: unknown) {
        patch({ error: errorText(error) });
      }
    },

    close() {
      stop();
      const { jobId, phase } = context.state();
      if (jobId !== undefined && phase === 'running') {
        void context
          .client()
          .cancelPhotoJob(jobId)
          .catch(() => undefined);
      }
      context.setState(INITIAL_PHOTO_ANNOTATION_STATE);
      context.redraw();
    },

    dispose() {
      stop();
    },
  };
}
