import { describe, expect, it } from 'vitest';
import { fullDateTime, relativeTime } from './chat-time';

describe('chat message times', () => {
  const now = Date.parse('2026-11-30T17:00:00Z');

  it('says how long ago a message was, in words', () => {
    expect(relativeTime('2026-11-30T13:00:00Z', now, 'en')).toBe('4 hours ago');
    expect(relativeTime('2026-11-29T17:00:00Z', now, 'en')).toBe('1 day ago');
    expect(relativeTime('2026-11-30T16:59:30Z', now, 'en')).toBe('now');
  });

  it('gives the full date and time for the hover text', () => {
    const text = fullDateTime('2026-11-30T13:45:00', 'en-US');
    expect(text).toMatch(/Nov 30, 2026/);
  });
});
