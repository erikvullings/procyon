import { describe, expect, it, vi } from 'vitest';
import {
  INITIAL_PHOTO_ANNOTATION_STATE,
  type PhotoAnnotationState,
} from './photo-annotation-state';
import { photoJobCard } from './photo-job-card';

const handlers = { onOpen: vi.fn(), onCancel: vi.fn(), onDismiss: vi.fn() };
const ROOT = { providerId: 'mock', uri: 'mock:///Pictures/Camera%20Roll' };

function withPhase(phase: PhotoAnnotationState['phase']): PhotoAnnotationState {
  return { ...INITIAL_PHOTO_ANNOTATION_STATE, root: ROOT, phase };
}

describe('photoJobCard', () => {
  it('shows nothing without a running or finished job', () => {
    expect(photoJobCard(INITIAL_PHOTO_ANNOTATION_STATE, handlers)).toBeUndefined();
    expect(photoJobCard(withPhase('confirm'), handlers)).toBeUndefined();
  });

  it('offers Cancel while running and names the decoded folder', () => {
    const card = photoJobCard(withPhase('running'), handlers);
    expect(card?.title).toContain('Camera Roll');
    expect(card?.finished).toBe(false);
    expect(card?.onCancel).toBe(handlers.onCancel);
    expect(card?.onDismiss).toBeUndefined();
  });

  it('offers Dismiss once finished, and no Cancel', () => {
    const card = photoJobCard(withPhase('finished'), handlers);
    expect(card?.finished).toBe(true);
    expect(card?.onDismiss).toBe(handlers.onDismiss);
    expect(card?.onCancel).toBeUndefined();
  });
});
