import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { Location, PhotoWriteBackPreview } from '../../models';
import {
  createPhotoWriteBackController,
  WRITE_BACK_PREVIEW_DEBOUNCE_MS,
} from './photo-write-back-controller';
import {
  canStartWriteBack,
  INITIAL_PHOTO_WRITE_BACK_STATE,
  needsEmbeddedAcknowledgement,
  type PhotoWriteBackState,
  refusalKey,
  summarizeWriteBack,
} from './photo-write-back-state';

const PHOTOS: Location[] = [
  { providerId: 'mock', uri: 'mock:///photos/a.jpg' },
  { providerId: 'mock', uri: 'mock:///photos/b.cr2' },
];

function setup() {
  const client = new MockFileManagerClient({ latencyMs: 0 });
  let state: PhotoWriteBackState = INITIAL_PHOTO_WRITE_BACK_STATE;
  const controller = createPhotoWriteBackController({
    client: () => client,
    state: () => state,
    setState: (next) => {
      state = next;
    },
    redraw: () => undefined,
  });
  return { client, controller, current: () => state };
}

describe('photo write-back controller', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('previews the explicit selection with sidecar defaults and keeps a backup', async () => {
    const { client, controller, current } = setup();
    const preview = vi.spyOn(client, 'previewPhotoWriteBack');
    await controller.open(PHOTOS);
    expect(preview).toHaveBeenCalledOnce();
    expect(preview.mock.calls[0]?.[0]).toEqual(PHOTOS);
    expect(preview.mock.calls[0]?.[1]).toMatchObject({
      target: 'sidecar',
      sidecarNaming: 'photoNameXmp',
      includeGeneratedTags: false,
      keepBackup: true,
      acceptEmbeddedWarning: false,
    });
    expect(current().phase).toBe('open');
    expect(summarizeWriteBack(current().preview as PhotoWriteBackPreview).ready).toBe(2);
  });

  it('previews again after a pause when options change, and aborts the previous request', async () => {
    const { client, controller, current } = setup();
    await controller.open(PHOTOS);
    const preview = vi.spyOn(client, 'previewPhotoWriteBack');
    controller.setOptions({ includeGeneratedTags: true });
    controller.setOptions({ includeGeneratedTags: true, minTagScore: 0.8 });
    expect(preview).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(WRITE_BACK_PREVIEW_DEBOUNCE_MS);
    expect(preview).toHaveBeenCalledOnce();
    expect(preview.mock.calls[0]?.[1]).toMatchObject({
      includeGeneratedTags: true,
      minTagScore: 0.8,
    });

    // A newer change aborts a preview still in flight.
    const signals: AbortSignal[] = [];
    preview.mockImplementation((_photos, _options, signal) => {
      if (signal !== undefined) signals.push(signal);
      return new Promise(() => undefined);
    });
    controller.setOptions({ keepBackup: false });
    await vi.advanceTimersByTimeAsync(WRITE_BACK_PREVIEW_DEBOUNCE_MS);
    controller.setOptions({ keepBackup: true });
    expect(signals[0]?.aborted).toBe(true);
    expect(current().options.keepBackup).toBe(true);
  });

  it('renders refusals and gates an embedded cloud write on the acknowledgement', async () => {
    const { controller, current } = setup();
    await controller.open(PHOTOS);
    controller.setOptions({ target: 'embedded' });
    await vi.advanceTimersByTimeAsync(WRITE_BACK_PREVIEW_DEBOUNCE_MS);
    const preview = current().preview as PhotoWriteBackPreview;
    expect(preview.photos[1]?.refusal).toBe('rawNotEmbeddable');
    expect(refusalKey(preview.photos[1]?.refusal)).toBe('refusal_rawNotEmbeddable');
    expect(needsEmbeddedAcknowledgement(preview)).toBe(true);
    expect(canStartWriteBack(current())).toBe(false);

    controller.setOptions({ acceptEmbeddedWarning: true });
    await vi.advanceTimersByTimeAsync(WRITE_BACK_PREVIEW_DEBOUNCE_MS);
    expect(current().options.acceptEmbeddedWarning).toBe(true);
    expect(canStartWriteBack(current())).toBe(true);

    // Another target never inherits the acknowledgement.
    controller.setOptions({ target: 'sidecar' });
    expect(current().options.acceptEmbeddedWarning).toBe(false);
  });

  it('starts with the chosen options and reports the photos left out', async () => {
    const { client, controller, current } = setup();
    await controller.open(PHOTOS);
    controller.setOptions({ target: 'embedded', acceptEmbeddedWarning: true, keepBackup: false });
    await vi.advanceTimersByTimeAsync(WRITE_BACK_PREVIEW_DEBOUNCE_MS);
    const start = vi.spyOn(client, 'startPhotoWriteBack');
    await controller.start();
    expect(start).toHaveBeenCalledOnce();
    expect(start.mock.calls[0]?.[0]).toEqual(PHOTOS);
    expect(start.mock.calls[0]?.[1]).toMatchObject({
      target: 'embedded',
      acceptEmbeddedWarning: true,
      keepBackup: false,
    });
    expect(current().phase).toBe('started');
    expect(current().leftOut).toHaveLength(1);
    expect(current().started).toBe(1);
  });

  it('does not start while nothing is ready or a needed acknowledgement is missing', async () => {
    const { client, controller, current } = setup();
    await controller.open(PHOTOS);
    controller.setOptions({ target: 'embedded' });
    await vi.advanceTimersByTimeAsync(WRITE_BACK_PREVIEW_DEBOUNCE_MS);
    const start = vi.spyOn(client, 'startPhotoWriteBack');
    await controller.start();
    expect(start).not.toHaveBeenCalled();
    expect(current().phase).toBe('open');
  });

  it('shows a failed preview and closes back to the initial state', async () => {
    const { client, controller, current } = setup();
    vi.spyOn(client, 'previewPhotoWriteBack').mockRejectedValue(new Error('boom'));
    await controller.open(PHOTOS);
    expect(current().error).toContain('boom');
    expect(current().previewing).toBe(false);
    controller.close();
    expect(current()).toEqual(INITIAL_PHOTO_WRITE_BACK_STATE);
  });
});
