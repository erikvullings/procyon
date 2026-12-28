import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createNativeDragFeed, type DragAssist, trackHtml5FileDrags } from './drag-assist';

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

describe('createNativeDragFeed', () => {
  const assist = {
    move: vi.fn(),
    leave: vi.fn(),
    end: vi.fn(async () => undefined),
  } satisfies DragAssist;
  const feed = createNativeDragFeed(assist, () => 2);

  beforeEach(() => vi.clearAllMocks());
  afterEach(() => feed({ type: 'settled' }));

  it('follows the drag in CSS pixels', () => {
    feed({ type: 'over', position: { x: 20, y: 40 } });
    expect(assist.move).toHaveBeenCalledWith(10, 20);
  });

  it('ends a drag that left the window at the next pointer movement', () => {
    feed({ type: 'leave' });
    expect(assist.leave).toHaveBeenCalled();
    expect(assist.end).not.toHaveBeenCalled();
    window.dispatchEvent(new Event('pointermove'));
    window.dispatchEvent(new Event('pointermove'));
    expect(assist.end).toHaveBeenCalledExactlyOnceWith(false);
  });

  it('keeps what was opened while the dropped paths are resolved', () => {
    feed({ type: 'leave' });
    feed({ type: 'over', position: { x: 2, y: 2 } });
    feed({ type: 'drop' });
    window.dispatchEvent(new Event('pointermove'));
    expect(assist.leave).toHaveBeenCalledTimes(2);
    expect(assist.end).not.toHaveBeenCalled();
  });

  it('closes what no drop claimed', () => {
    feed({ type: 'drop' });
    feed({ type: 'settled' });
    expect(assist.end).toHaveBeenCalledExactlyOnceWith(false);
  });
});
