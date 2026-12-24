import { describe, expect, it } from 'vitest';
import { webPageOf } from './web-address';

describe('webPageOf', () => {
  it('opens web addresses, with or without their scheme', () => {
    expect(webPageOf('https://example.com/login?a=1')).toBe('https://example.com/login?a=1');
    expect(webPageOf(' example.com ')).toBe('https://example.com/');
    expect(webPageOf('nas.local:8080/admin')).toBe('https://nas.local:8080/admin');
  });

  it('refuses anything that is not a plain web page', () => {
    for (const address of [
      '',
      'my bank',
      'javascript:alert(1)',
      'file:///etc/passwd',
      'android://token@com.example/',
      'mailto:ann@example.com',
      'https://ann:secret@example.com/',
    ]) {
      expect(webPageOf(address), address).toBeUndefined();
    }
  });
});
