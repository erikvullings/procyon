import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { type DragAssist, trackHtml5FileDrags } from './drag-assist';

function drag(type: string, init: Partial<Record<string, unknown>> = {}): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperties(
    event,
    Object.fromEntries(
      Object.entries({
        clientX: 5,
        clientY: 6,
        relatedTarget: null,
        dataTransfer: { types: ['text/plain'], dropEffect: 'none' },
        ...init,
      }).map(([key, value]) => [key, { value }]),
    ),
  );
  return event;
}

describe('trackHtml5FileDrags', () => {
  const assist = {
    move: vi.fn(),
    leave: vi.fn(),
    end: vi.fn(async () => undefined),
  } satisfies DragAssist;
  let stop: () => void;

  beforeEach(() => {
    vi.clearAllMocks();
    stop = trackHtml5FileDrags(assist);
  });
  afterEach(() => {
    stop();
    document.body.replaceChildren();
  });

  it('follows a drag of files or text, not of anything else', () => {
    document.body.dispatchEvent(drag('dragover'));
    expect(assist.move).toHaveBeenCalledWith(5, 6);
    assist.move.mockClear();
    document.body.dispatchEvent(drag('dragover', { dataTransfer: { types: ['text/html'] } }));
    expect(assist.move).not.toHaveBeenCalled();
  });

  it('ends with a drop', () => {
    document.body.dispatchEvent(drag('dragover'));
    document.body.dispatchEvent(drag('drop'));
    expect(assist.end).toHaveBeenCalledExactlyOnceWith(true);
  });

  it('notices the end of a drag whose source row is gone', () => {
    const row = document.body.appendChild(document.createElement('div'));
    row.dispatchEvent(drag('dragstart'));
    document.body.dispatchEvent(drag('dragover'));
    row.remove();
    row.dispatchEvent(drag('dragend'));
    expect(assist.end).toHaveBeenCalledExactlyOnceWith(false);
  });

  it('stops at the window edge and ends on the next pointer movement', () => {
    document.body.dispatchEvent(drag('dragover'));
    document.body.dispatchEvent(drag('dragleave', { clientX: 0, clientY: 0 }));
    expect(assist.leave).toHaveBeenCalled();
    window.dispatchEvent(new Event('pointermove'));
    window.dispatchEvent(new Event('pointermove'));
    expect(assist.end).toHaveBeenCalledExactlyOnceWith(false);
  });
});
