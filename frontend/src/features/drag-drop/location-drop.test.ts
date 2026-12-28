import { describe, expect, it, vi } from 'vitest';

import type { Location } from '../../models';
import type { DropEventState } from './drag-drop';
import { createLocationDrop, type LocationDropHost } from './location-drop';

const location = (path: string): Location => ({ providerId: 'mock', uri: `mock:///${path}` });
const modifiers = { altKey: false, ctrlKey: false, metaKey: false };

function host(overrides: Partial<LocationDropHost> = {}) {
  return {
    platform: () => 'linux' as const,
    draggedLocations: () => [location('from/a.txt')],
    clearDraggedLocations: vi.fn(),
    nativeDropInProgress: () => false,
    acceptsOsFiles: () => false,
    uploadDrop: vi.fn(),
    copy: vi.fn(),
    move: vi.fn(),
    reportError: vi.fn(),
    requestDroppedFile: vi.fn(),
    ...overrides,
  };
}

function textDrag(data: Record<string, string>, extra: Partial<DropEventState> = {}) {
  const dataTransfer = {
    types: Object.keys(data),
    getData: (type: string) => data[type] ?? '',
    effectAllowed: 'all',
    dropEffect: 'none',
  } as unknown as DataTransfer;
  return { ...modifiers, dataTransfer, ...extra };
}

describe('createLocationDrop', () => {
  it('moves the dragged selection, or copies it with the modifier', () => {
    const deps = host();
    const drop = createLocationDrop(deps);
    expect(drop.over(location('to'), true, modifiers)).toBe(true);
    drop.drop(location('to'), true, modifiers);
    expect(deps.move).toHaveBeenCalledWith([location('from/a.txt')], location('to'));
    drop.drop(location('to'), true, { ...modifiers, ctrlKey: true });
    expect(deps.copy).toHaveBeenCalledOnce();
    expect(deps.clearDraggedLocations).toHaveBeenCalled();
  });

  it('rejects invalid targets, saying why except when nothing would change', () => {
    const deps = host();
    const drop = createLocationDrop(deps);
    expect(drop.over(location('to'), false, modifiers)).toBe(false);
    drop.drop(location('to'), false, modifiers);
    expect(deps.reportError).toHaveBeenCalledOnce();
    drop.drop(location('from'), true, modifiers);
    expect(deps.reportError).toHaveBeenCalledOnce();
    expect(deps.move).not.toHaveBeenCalled();
  });

  it('uploads files from the computer to a writable target only', () => {
    const deps = host({ acceptsOsFiles: () => true });
    const drop = createLocationDrop(deps);
    const event = textDrag({ Files: '' });
    expect(drop.over(location('to'), false, event)).toBe(false);
    drop.drop(location('to'), false, event);
    expect(deps.uploadDrop).not.toHaveBeenCalled();
    drop.drop(location('to'), true, event);
    expect(deps.uploadDrop).toHaveBeenCalledWith(event.dataTransfer, location('to'));
  });

  it('asks to create a file from dropped text, ignoring a stale in-app selection', () => {
    const deps = host();
    const drop = createLocationDrop(deps);
    const event = textDrag({ 'text/plain': 'Hello' });
    expect(drop.over(location('from'), true, event)).toBe(true);
    drop.drop(location('from'), true, event);
    expect(deps.requestDroppedFile).toHaveBeenCalledWith(location('from'), {
      name: 'Hello.txt',
      content: 'Hello',
    });
    expect(deps.move).not.toHaveBeenCalled();
  });

  it('downloads a dropped file link with Alt', () => {
    const deps = host();
    const event = textDrag({ 'text/uri-list': 'https://example.com/a.png' }, { altKey: true });
    createLocationDrop(deps).drop(location('to'), true, event);
    expect(deps.requestDroppedFile).toHaveBeenCalledWith(location('to'), {
      name: 'a.png',
      sourceUrl: 'https://example.com/a.png',
    });
  });

  it('accepts only a link effect when the source allows nothing else', () => {
    const event = textDrag({ 'text/uri-list': 'https://example.com' });
    Object.assign(event.dataTransfer as DataTransfer, { effectAllowed: 'link' });
    createLocationDrop(host()).over(location('to'), true, event);
    expect(event.dataTransfer?.dropEffect).toBe('link');
  });

  it('leaves text dragged onto a text field to the field', () => {
    const event = textDrag({ 'text/plain': 'x' }, { target: document.createElement('input') });
    expect(createLocationDrop(host()).over(location('to'), true, event)).toBe(false);
  });

  it('refuses read-only targets and oversized text', () => {
    const deps = host();
    const drop = createLocationDrop(deps);
    expect(drop.over(location('to'), false, textDrag({ 'text/plain': 'x' }))).toBe(false);
    drop.drop(location('to'), true, textDrag({ 'text/plain': 'x'.repeat(600_000) }));
    expect(deps.requestDroppedFile).not.toHaveBeenCalled();
    expect(deps.reportError).toHaveBeenCalledOnce();
  });
});
