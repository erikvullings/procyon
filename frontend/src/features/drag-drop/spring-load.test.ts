import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createSpringLoader, type SpringTarget } from './spring-load';

function target(key: string, log: string[], scope = key): SpringTarget {
  return {
    key,
    scope,
    open: () => {
      log.push(`open ${key}`);
      return () => {
        log.push(`restore ${key}`);
      };
    },
  };
}

describe('createSpringLoader', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('opens a target hovered for the delay, once', () => {
    const log: string[] = [];
    const loader = createSpringLoader(() => 700);
    loader.hover(target('a', log), 10, 10);
    vi.advanceTimersByTime(699);
    loader.hover(target('a', log), 11, 10);
    expect(log).toEqual([]);
    vi.advanceTimersByTime(1);
    loader.hover(target('a', log), 11, 10);
    vi.advanceTimersByTime(2000);
    expect(log).toEqual(['open a']);
  });

  it('starts over when the pointer moves to another target or away', () => {
    const log: string[] = [];
    const loader = createSpringLoader(() => 700);
    loader.hover(target('a', log), 10, 10);
    vi.advanceTimersByTime(500);
    loader.hover(target('b', log), 10, 40);
    vi.advanceTimersByTime(500);
    loader.hover(undefined, 10, 90);
    vi.advanceTimersByTime(500);
    expect(log).toEqual([]);
  });

  it('waits for the pointer to move before opening what appeared underneath it', () => {
    const log: string[] = [];
    const loader = createSpringLoader(() => 700);
    loader.hover(target('a', log), 10, 10);
    vi.advanceTimersByTime(700);
    loader.hover(target('b', log), 10, 10);
    vi.advanceTimersByTime(700);
    expect(log).toEqual(['open a']);
    loader.hover(target('b', log), 10, 20);
    vi.advanceTimersByTime(700);
    expect(log).toEqual(['open a', 'open b']);
  });

  it('is off with a delay of 0', () => {
    const log: string[] = [];
    const loader = createSpringLoader(() => 0);
    loader.hover(target('a', log), 10, 10);
    vi.advanceTimersByTime(5000);
    expect(log).toEqual([]);
  });

  it('restores each scope to where it first was, newest first, without a drop', async () => {
    const log: string[] = [];
    const loader = createSpringLoader(() => 100);
    for (const [index, next] of [
      target('tab', log),
      target('one', log, 'pane'),
      target('two', log, 'pane'),
    ].entries()) {
      loader.hover(next, 10, index * 20);
      vi.advanceTimersByTime(100);
    }
    await loader.end(false);
    expect(log).toEqual(['open tab', 'open one', 'open two', 'restore one', 'restore tab']);
  });

  it('keeps the opened location after a drop and cancels a pending timer', async () => {
    const log: string[] = [];
    const loader = createSpringLoader(() => 100);
    loader.hover(target('a', log), 10, 10);
    vi.advanceTimersByTime(100);
    loader.hover(target('b', log), 10, 40);
    await loader.end(true);
    vi.advanceTimersByTime(500);
    await loader.end(false);
    expect(log).toEqual(['open a']);
  });
});
