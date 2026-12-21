import { afterEach, describe, expect, it } from 'vitest';
import { formatBytes, formatDateTime, formatNumber } from './format';
import { setLocale } from './index';

describe('format', () => {
  afterEach(() => setLocale('en'));

  it('uses the decimal comma of German for sizes and numbers', () => {
    setLocale('de');

    expect(formatBytes(1_572_864)).toBe('1,5 MiB');
    expect(formatNumber(0.5, 2)).toBe('0,50');
  });

  it('uses the decimal point of English and no decimals for bytes', () => {
    setLocale('en');

    expect(formatBytes(1_572_864)).toBe('1.5 MiB');
    expect(formatBytes(812)).toBe('812 B');
  });

  it('groups thousands as the language does', () => {
    setLocale('de');
    expect(formatNumber(1234567)).toBe('1.234.567');
    setLocale('en');
    expect(formatNumber(1234567)).toBe('1,234,567');
  });

  it('formats a timestamp in the interface language', () => {
    setLocale('nl');

    expect(formatDateTime(Date.UTC(2026, 11, 20, 8, 59))).toMatch(/dec/i);
  });
});
