import { describe, expect, it } from 'vitest';
import type { PhotoJobProgress } from '../../models';
import {
  formatDuration,
  importedAndGenerated,
  unavailableReasonKey,
} from './photo-annotation-state';

function progress(change: Partial<PhotoJobProgress>): PhotoJobProgress {
  return {
    jobId: 'j',
    status: 'running',
    discovered: 10,
    processed: 10,
    failed: 0,
    removed: 0,
    skippedFolders: 0,
    skippedUnchanged: 0,
    xmpImported: 0,
    stageRuns: [],
    stageTimings: [],
    unavailableStages: [],
    captionsPending: 0,
    captionsTotal: 0,
    ...change,
  };
}

describe('photo annotation state', () => {
  it('maps each unavailable reason to its own explanation', () => {
    const key = (
      reason: 'needsGemmaImageLibrary' | 'needsVisionModel' | 'remoteModelNeedsConsent' | 'other',
    ) => unavailableReasonKey({ stage: 's', reason });
    expect(key('needsVisionModel')).toBe('needsVisionModel');
    expect(key('remoteModelNeedsConsent')).toBe('remoteModelNeedsConsent');
    expect(key('needsGemmaImageLibrary')).toBe('needsGemmaImageLibrary');
    expect(key('other')).toBe('otherReason');
    expect(unavailableReasonKey({ stage: 'faces', reason: 'facesUnavailable' })).toBe(
      'facesUnavailable',
    );
  });

  it('formats durations', () => {
    expect(formatDuration(undefined)).toBe('');
    expect(formatDuration(null)).toBe('');
    expect(formatDuration(35)).toBe('35s');
    expect(formatDuration(250)).toBe('4m 10s');
    expect(formatDuration(3900)).toBe('1h 05m');
  });

  it('splits imported from generated and leaves failures out', () => {
    expect(importedAndGenerated(progress({ processed: 10, failed: 2, xmpImported: 3 }))).toEqual({
      imported: 3,
      generated: 5,
    });
    expect(importedAndGenerated(progress({ processed: 2, xmpImported: 5 }))).toEqual({
      imported: 2,
      generated: 0,
    });
  });

  it('maps the reason code to a translation key', () => {
    expect(unavailableReasonKey({ stage: 'embedding', reason: 'needsGemmaImageLibrary' })).toBe(
      'needsGemmaImageLibrary',
    );
    expect(unavailableReasonKey({ stage: 'x', reason: 'other', detail: 'why' })).toBe(
      'otherReason',
    );
  });
});
