import { describe, expect, it } from 'vitest';

import { createInitialAppState } from '../state';
import { isOverlayOpen, type OverlayHost, setOverlay } from './overlays';

describe('shell overlays in the state tree', () => {
  it('reports every overlay closed before the tree exists and ignores writes', () => {
    const host: OverlayHost = { appState: undefined };

    setOverlay(host, 'about', true);

    expect(isOverlayOpen(host, 'about')).toBe(false);
    expect(host.appState).toBeUndefined();
  });

  it('opens and closes an overlay synchronously, leaving the others alone', () => {
    const host: OverlayHost = { appState: createInitialAppState('mock') };

    setOverlay(host, 'commandPalette', true);
    setOverlay(host, 'about', true);
    setOverlay(host, 'about', false);

    expect(isOverlayOpen(host, 'commandPalette')).toBe(true);
    expect(isOverlayOpen(host, 'about')).toBe(false);
  });

  it('keeps the same tree when the overlay is already in the requested state', () => {
    const host: OverlayHost = { appState: createInitialAppState('mock') };
    const before = host.appState;

    setOverlay(host, 'activity', false);

    expect(host.appState).toBe(before);
  });
});
