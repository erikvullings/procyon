import { describe, expect, it } from 'vitest';
import { defaultSaveName, saveEditOf } from './save-as';

const arrangement = [{ page: 2, rotate: 90 }];

describe('Save as', () => {
  it('suggests a name beside the original', () => {
    expect(defaultSaveName('Scan.PDF')).toBe('Scan-edited.pdf');
    expect(defaultSaveName('scan')).toBe('scan-edited.pdf');
  });

  it('asks for the arranged pages under the chosen name', () => {
    expect(saveEditOf({ arrangement, name: 'out', removeProtection: false })).toEqual({
      action: 'arrange',
      arrangement,
      name: 'out.pdf',
    });
  });

  it('keeps protection unless removal is chosen', () => {
    const request = { arrangement, name: 'out.pdf', password: 's', removeProtection: false };

    expect(saveEditOf(request)).toEqual({
      action: 'arrange',
      arrangement,
      name: 'out.pdf',
      password: 's',
    });
    expect(saveEditOf({ ...request, removeProtection: true })?.removeProtection).toBe(true);
  });

  it('refuses an empty name or a path', () => {
    for (const name of ['', '  ', '../out', 'a/b.pdf', '..']) {
      expect(saveEditOf({ arrangement, name, removeProtection: false })).toBeUndefined();
    }
  });
});
