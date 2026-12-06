import { describe, expect, it } from 'vitest';
import { needsLightBackdrop } from './image-backdrop';

function pixels(spec: readonly (readonly [number, number, number, number])[]): Uint8ClampedArray {
  return Uint8ClampedArray.from(spec.flat());
}

describe('needsLightBackdrop', () => {
  it('flags a mostly transparent image whose visible pixels are dark', () => {
    const data = pixels([
      [0, 0, 0, 255],
      [10, 10, 10, 255],
      [0, 0, 0, 0],
      [0, 0, 0, 0],
      [0, 0, 0, 0],
    ]);
    expect(needsLightBackdrop(data)).toBe(true);
  });

  it('leaves transparent images with light or coloured content alone', () => {
    const data = pixels([
      [240, 240, 240, 255],
      [200, 30, 30, 255],
      [0, 0, 0, 0],
      [0, 0, 0, 0],
    ]);
    expect(needsLightBackdrop(data)).toBe(false);
  });

  it('leaves fully opaque dark images (photos) alone', () => {
    const data = pixels([
      [5, 5, 5, 255],
      [20, 10, 10, 255],
      [0, 0, 0, 255],
      [30, 30, 30, 255],
    ]);
    expect(needsLightBackdrop(data)).toBe(false);
  });

  it('ignores an empty or fully transparent image', () => {
    expect(needsLightBackdrop(pixels([]))).toBe(false);
    expect(
      needsLightBackdrop(
        pixels([
          [0, 0, 0, 0],
          [0, 0, 0, 0],
        ]),
      ),
    ).toBe(false);
  });
});
