import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { Location } from '../../models';
import { createPhotoAnnotationController } from './photo-annotation-controller';
import {
  INITIAL_PHOTO_ANNOTATION_STATE,
  type PhotoAnnotationState,
} from './photo-annotation-state';

const ROOT: Location = { providerId: 'mock', uri: 'mock:///photos' };

function setup() {
  const client = new MockFileManagerClient({ latencyMs: 0 });
  let state: PhotoAnnotationState = INITIAL_PHOTO_ANNOTATION_STATE;
  const deleteSidecars = vi.fn().mockResolvedValue(undefined);
  const ensureIndexed = vi.fn().mockResolvedValue(undefined);
  const controller = createPhotoAnnotationController({
    client: () => client,
    state: () => state,
    setState: (next) => {
      state = next;
    },
    deleteSidecars,
    ensureIndexed,
    redraw: () => undefined,
  });
  return { client, controller, current: () => state, deleteSidecars, ensureIndexed };
}

describe('photo annotation controller', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('shows the estimate and waits for the person before starting', async () => {
    const { client, controller, current } = setup();
    const start = vi.spyOn(client, 'startPhotoJob');
    await controller.open(ROOT);
    expect(current().phase).toBe('confirm');
    expect(current().estimate?.photos).toBeGreaterThan(0);
    expect(start).not.toHaveBeenCalled();
  });

  it('starts without captions unless the person asks, and sizes the run again when they do', async () => {
    const { client, controller, current } = setup();
    const estimate = vi.spyOn(client, 'estimatePhotoJob');
    const start = vi.spyOn(client, 'startPhotoJob');
    await controller.open(ROOT);
    expect(estimate).toHaveBeenLastCalledWith(ROOT, { captions: false });

    await controller.setCaptions(true);
    expect(current().captions).toBe(true);
    expect(current().phase).toBe('confirm');
    expect(estimate).toHaveBeenLastCalledWith(ROOT, { captions: true });
    expect(current().estimate?.unavailableStages.map((stage) => stage.reason)).toContain(
      'needsVisionModel',
    );

    await controller.confirm();
    expect(start).toHaveBeenCalledWith(ROOT, { captions: true });
  });

  it('keeps captions off by default when the job starts', async () => {
    const { client, controller } = setup();
    const start = vi.spyOn(client, 'startPhotoJob');
    await controller.open(ROOT);
    await controller.confirm();
    expect(start).toHaveBeenCalledWith(ROOT, { captions: false });
  });

  it('runs to completion, reports failures and the unavailable stage', async () => {
    const { controller, current } = setup();
    await controller.open(ROOT);
    await controller.confirm();
    expect(current().phase).toBe('running');
    await vi.advanceTimersByTimeAsync(5000);
    expect(current().phase).toBe('finished');
    expect(current().progress?.status).toBe('completed');
    expect(current().progress?.unavailableStages[0]?.reason).toBe('needsGemmaImageLibrary');
    expect(current().failures).toHaveLength(1);
    expect(current().failuresTotal).toBe(1);
  });

  it('cancels a running job', async () => {
    const { client, controller, current } = setup();
    const cancel = vi.spyOn(client, 'cancelPhotoJob');
    await controller.open(ROOT);
    await controller.confirm();
    await controller.cancel();
    await vi.advanceTimersByTimeAsync(2000);
    expect(cancel).toHaveBeenCalledOnce();
    expect(current().progress?.status).toBe('cancelled');
    expect(current().phase).toBe('finished');
  });

  it('closing a running job only hides the window; the job keeps running', async () => {
    const { client, controller, current } = setup();
    const cancel = vi.spyOn(client, 'cancelPhotoJob');
    await controller.open(ROOT);
    await controller.confirm();
    controller.close();
    expect(cancel).not.toHaveBeenCalled();
    expect(current()).toMatchObject({ phase: 'running', visible: false });
    controller.show();
    expect(current().visible).toBe(true);
    controller.dispose();
  });

  it('dismissing a finished job clears it; a running job cannot be dismissed', async () => {
    const { controller, current } = setup();
    await controller.open(ROOT);
    await controller.confirm();
    controller.dismiss();
    expect(current().phase).toBe('running');
    await vi.waitFor(() => expect(current().phase).toBe('finished'), { timeout: 10_000 });
    controller.close();
    expect(current().visible).toBe(false);
    controller.dismiss();
    expect(current()).toEqual(INITIAL_PHOTO_ANNOTATION_STATE);
  });

  it('closing before a job starts resets the state', async () => {
    const { controller, current } = setup();
    await controller.open(ROOT);
    controller.close();
    expect(current()).toEqual(INITIAL_PHOTO_ANNOTATION_STATE);
  });

  it('keeps the estimate and the confirm phase on screen while captions are sized again', async () => {
    const { client, controller, current } = setup();
    await controller.open(ROOT);
    const before = current().estimate;
    let release: (value: unknown) => void = () => undefined;
    vi.spyOn(client, 'estimatePhotoJob').mockReturnValueOnce(
      new Promise((resolve) => {
        release = resolve;
      }) as never,
    );
    const pending = controller.setCaptions(true);
    expect(current()).toMatchObject({ phase: 'confirm', captions: true });
    expect(current().estimate).toEqual(before);
    release(before);
    await pending;
  });

  it('indexes the folder before sizing it, so annotate needs no separate enrolment', async () => {
    const { client, controller, ensureIndexed } = setup();
    const estimate = vi.spyOn(client, 'estimatePhotoJob');
    await controller.open(ROOT);
    expect(ensureIndexed).toHaveBeenCalledWith(ROOT);
    expect(ensureIndexed.mock.invocationCallOrder[0]).toBeLessThan(
      estimate.mock.invocationCallOrder[0] ?? Infinity,
    );
  });

  it('shows an indexing failure and sizes nothing', async () => {
    const { client, controller, current, ensureIndexed } = setup();
    const estimate = vi.spyOn(client, 'estimatePhotoJob');
    ensureIndexed.mockRejectedValue(new Error('excluded'));
    await controller.open(ROOT);
    expect(current().error).toBe('excluded');
    expect(current().estimate).toBeUndefined();
    expect(estimate).not.toHaveBeenCalled();
  });

  it('surfaces a typed rejection from the estimate', async () => {
    const { client, controller, current } = setup();
    vi.spyOn(client, 'estimatePhotoJob').mockRejectedValue(new Error('boom'));
    await controller.open(ROOT);
    expect(current().error).toBeDefined();
    expect(current().estimate).toBeUndefined();
  });

  it('lists orphaned sidecars without deleting anything until the person asks', async () => {
    const { controller, current, deleteSidecars } = setup();
    await controller.openOrphans(ROOT);
    expect(current().phase).toBe('orphans');
    expect(current().orphans.length).toBe(current().orphansTotal);
    expect(current().orphans.length).toBeGreaterThan(0);
    expect(deleteSidecars).not.toHaveBeenCalled();

    await controller.deleteOrphans();
    expect(deleteSidecars).toHaveBeenCalledWith(current().orphans);
  });
});
