import { describe, expect, it } from 'vitest';
import { canShare, expiryInstant } from './share-link-actions';

describe('canShare', () => {
  it('offers share links for OneDrive only', () => {
    expect(canShare({ providerId: 'onedrive', uri: 'onedrive://c/a.txt' })).toBe(true);
    expect(canShare({ providerId: 'local', uri: 'file:///a.txt' })).toBe(false);
  });
});

describe('expiryInstant', () => {
  it('is the end of the chosen local day', () => {
    const instant = expiryInstant('2027-01-02');
    expect(instant).toBeDefined();
    const end = new Date(instant ?? '');
    expect([end.getFullYear(), end.getMonth(), end.getDate()]).toEqual([2027, 0, 2]);
    expect([end.getHours(), end.getMinutes()]).toEqual([23, 59]);
  });

  it('is absent without a date', () => {
    expect(expiryInstant('')).toBeUndefined();
    expect(expiryInstant('soon')).toBeUndefined();
  });
});
