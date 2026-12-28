import { describe, expect, it } from 'vitest';
import { readableLabelColour } from './disk-usage-view';

describe('readableLabelColour', () => {
  it('keeps the themed label when it reads on a light strip', () => {
    expect(readableLabelColour([240, 236, 228], [29, 27, 25])).toBe('rgb(29 27 25)');
  });

  it('switches to white on a dark strip when the themed label is dark', () => {
    expect(readableLabelColour([38, 38, 43], [29, 27, 25])).toBe('rgb(255 255 255)');
  });

  it('falls back to white or black when no theme label is set', () => {
    expect(readableLabelColour([20, 20, 20], undefined)).toBe('rgb(255 255 255)');
    expect(readableLabelColour([245, 245, 245], undefined)).toBe('rgb(0 0 0)');
  });
});
