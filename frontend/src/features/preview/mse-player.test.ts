import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fragmentAt, MsePlayer, nextFragment } from './mse-player';

class FakeBuffer extends EventTarget {
  updating = false;
  readonly appended: number[] = [];
  appendBuffer(bytes: ArrayBuffer): void {
    this.appended.push(new Uint8Array(bytes)[0] ?? -1);
    queueMicrotask(() => this.dispatchEvent(new Event('updateend')));
  }
  remove(): void {
    queueMicrotask(() => this.dispatchEvent(new Event('updateend')));
  }
}

class FakeSource extends EventTarget {
  readonly buffer = new FakeBuffer();
  readyState = 'open';
  duration = 0;
  mimeType = '';
  addSourceBuffer(type: string): FakeBuffer {
    this.mimeType = type;
    return this.buffer;
  }
  endOfStream(): void {
    this.readyState = 'ended';
  }
}

const starts = [0, 2, 4, 40, 80];

describe('MSE player', () => {
  beforeEach(() => {
    URL.createObjectURL = vi.fn(() => 'blob:stream');
    URL.revokeObjectURL = vi.fn();
  });

  it('finds the fragment of a position and what to fetch next', () => {
    expect(fragmentAt(starts, 3)).toBe(1);
    expect(nextFragment(starts, new Set([0, 1]), 0)).toBe(2);
    expect(nextFragment(starts, new Set([0, 1, 2]), 0)).toBeUndefined();
    expect(nextFragment(starts, new Set(), 45)).toBe(3);
  });

  it('appends the initialization segment, then fragments around the position', async () => {
    const source = new FakeSource();
    const media = document.createElement('video');
    const load = vi.fn((part: number | undefined) =>
      Promise.resolve(new Uint8Array([part === undefined ? 100 : part]).buffer),
    );
    const onError = vi.fn();
    const player = new MsePlayer(media, {
      mimeType: 'video/mp4; codecs="avc1.640028"',
      durationSeconds: 90,
      fragmentStarts: starts,
      load,
      onError,
      createMediaSource: () => source as unknown as MediaSource,
    });
    source.dispatchEvent(new Event('sourceopen'));
    await vi.waitFor(() => expect(source.buffer.appended).toEqual([100, 0, 1, 2]));

    media.currentTime = 80;
    media.dispatchEvent(new Event('seeking'));
    await vi.waitFor(() => expect(source.buffer.appended).toEqual([100, 0, 1, 2, 4]));
    expect(source.readyState).toBe('ended');
    expect(source.duration).toBe(90);
    expect(onError).not.toHaveBeenCalled();
    player.dispose();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:stream');
  });

  it('reports a refused stream once', async () => {
    const source = new FakeSource();
    const onError = vi.fn();
    new MsePlayer(document.createElement('video'), {
      mimeType: 'video/mp4',
      durationSeconds: 0,
      fragmentStarts: starts,
      load: () => Promise.reject(new Error('gone')),
      onError,
      createMediaSource: () => source as unknown as MediaSource,
    });
    source.dispatchEvent(new Event('sourceopen'));
    await vi.waitFor(() => expect(onError).toHaveBeenCalledTimes(1));
  });
});
