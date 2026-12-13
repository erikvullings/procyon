import { afterEach, describe, expect, it } from 'vitest';
import { setLocale } from '../../i18n';
import { labelName } from './photo-record-view';

afterEach(() => setLocale('en'));

describe('labelName', () => {
  it('shows a built-in label in the interface language', () => {
    setLocale('de');
    expect(labelName('garden')).toBe('Garten');
    expect(labelName('city street')).toBe('Stadtstraße');
  });

  it('keeps the English term in English and a label the person typed as it is', () => {
    expect(labelName('garden')).toBe('garden');
    setLocale('de');
    expect(labelName('my cat')).toBe('my cat');
  });
});
