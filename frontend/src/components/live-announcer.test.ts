import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { setLocale } from '../i18n';
import { announce, LiveAnnouncer, resetAnnouncer } from './live-announcer';

let root: HTMLElement;

const polite = (): HTMLElement => root.querySelector('[role="status"]') as HTMLElement;
const assertive = (): HTMLElement => root.querySelector('[role="alert"]') as HTMLElement;
const text = (element: HTMLElement): string => (element.textContent ?? '').trim();

beforeEach(() => {
  vi.useFakeTimers();
  setLocale('en');
  resetAnnouncer();
  root = document.createElement('div');
  document.body.appendChild(root);
  m.mount(root, LiveAnnouncer);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  vi.useRealTimers();
});

describe('LiveAnnouncer', () => {
  it('has a polite and an assertive region, both empty and visually hidden', () => {
    expect(polite().getAttribute('aria-live')).toBe('polite');
    expect(assertive().getAttribute('aria-live')).toBe('assertive');
    for (const region of [polite(), assertive()]) {
      expect(region.classList.contains('fm-live-region')).toBe(true);
      expect(region.getAttribute('aria-atomic')).toBe('true');
      expect(text(region)).toBe('');
    }
  });

  it('writes polite text to the status region and assertive text to the alert region', () => {
    announce('Copy completed');
    announce('Move failed', { assertive: true });
    vi.advanceTimersByTime(200);

    expect(text(polite())).toBe('Copy completed');
    expect(text(assertive())).toBe('Move failed');
  });

  it('joins messages that arrive together and counts the ones it leaves out', () => {
    for (const name of ['a', 'b', 'c', 'd', 'e']) announce(name);
    vi.advanceTimersByTime(200);

    expect(text(polite())).toBe('a. b. c. 2 more updates');
  });

  it('never counts a priority message away, and says it first', () => {
    for (const name of ['a', 'b', 'c', 'd', 'e']) announce(name);
    announce('Copy needs your decision', { priority: true });
    vi.advanceTimersByTime(200);

    expect(text(polite())).toBe('Copy needs your decision. a. b. 3 more updates');
  });

  it('keeps every priority message, however many arrive', () => {
    for (const name of ['a', 'b', 'c', 'd']) announce(name, { priority: true });
    announce('e');
    vi.advanceTimersByTime(200);

    expect(text(polite())).toBe('a. b. c. d. 1 more update');
  });

  it('writes the polite region at most once a second', () => {
    announce('first');
    vi.advanceTimersByTime(200);
    announce('second');
    vi.advanceTimersByTime(200);
    expect(text(polite())).toBe('first');

    vi.advanceTimersByTime(1000);
    expect(text(polite())).toBe('second');
  });

  it('changes the text when the same message is said twice, so it is read again', () => {
    announce('Copy completed');
    vi.advanceTimersByTime(200);
    const first = polite().textContent;
    vi.advanceTimersByTime(2000);
    announce('Copy completed');
    vi.advanceTimersByTime(200);

    expect(polite().textContent).not.toBe(first);
    expect(text(polite())).toBe('Copy completed');
  });
});
