import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { localDate } from '../features/notes/notes-state';
import { CaptureWindow, isCaptureWindow } from './capture-window';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('CaptureWindow', () => {
  it('appends the line on Enter and closes', async () => {
    const client = {
      captureNote: vi.fn(async () => ({
        location: { providerId: 'local', uri: 'file:///n/inbox.md' },
        path: 'inbox.md',
        created: false,
      })),
      closeQuickCapture: vi.fn(async () => undefined),
      getSettings: vi.fn(() => Promise.reject(new Error('none'))),
    };
    m.mount(root, { view: () => m(CaptureWindow, { client }) });
    const input = root.querySelector('input') as HTMLInputElement;
    input.value = 'call back';
    input.dispatchEvent(new Event('input'));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await vi.waitFor(() => expect(client.closeQuickCapture).toHaveBeenCalled());
    expect(client.captureNote).toHaveBeenCalledWith('call back', localDate());
  });

  it('is chosen by the capture query only', () => {
    expect(isCaptureWindow('?capture=1')).toBe(true);
    expect(isCaptureWindow('?viewer=x')).toBe(false);
  });
});
