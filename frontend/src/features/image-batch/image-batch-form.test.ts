import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models';
import {
  DEFAULT_FORM,
  EMAIL_TRANSFORM,
  formFrom,
  isTransformableImage,
  transformOf,
} from './image-batch-form';

const file = (name: string): EntrySummary => ({ name, kind: 'file' }) as EntrySummary;

describe('image batch form', () => {
  it('asks for nothing when no change is chosen', () => {
    expect(transformOf(DEFAULT_FORM)).toBeUndefined();
  });

  it('builds the request from the chosen options only', () => {
    expect(
      transformOf({
        ...DEFAULT_FORM,
        resizeMode: 'width',
        resizeValue: '800',
        format: 'webp',
        suffix: '-web',
      }),
    ).toEqual({
      resize: { mode: 'width', value: 800, onlyShrink: true },
      format: 'webp',
      quality: 85,
      metadata: 'keep',
      suffix: '-web',
    });
  });

  it('refuses a size that is not a positive number', () => {
    for (const resizeValue of ['', '0', '-3', '1.5', 'abc']) {
      expect(transformOf({ ...DEFAULT_FORM, resizeMode: 'width', resizeValue })).toBeUndefined();
    }
  });

  it('refuses a suffix that could leave the folder', () => {
    const form = { ...DEFAULT_FORM, turn: 'half' as const, suffix: '../x' };

    expect(transformOf(form)).toBeUndefined();
  });

  it('round-trips the email preset through the form', () => {
    expect(transformOf(formFrom(EMAIL_TRANSFORM))).toEqual(EMAIL_TRANSFORM);
  });

  it('keeps the kept fields only when stripping', () => {
    const form = { ...DEFAULT_FORM, keep: ['copyright' as const] };

    expect(transformOf({ ...form, metadata: 'strip' })?.keep).toEqual(['copyright']);
    expect(transformOf({ ...form, metadata: 'removeLocation' })?.keep).toBeUndefined();
  });

  it('accepts only pictures the backend can read', () => {
    expect(['a.JPG', 'b.png', 'c.tiff'].map((name) => isTransformableImage(file(name)))).toEqual([
      true,
      true,
      true,
    ]);
    expect(isTransformableImage(file('d.heic'))).toBe(false);
    expect(isTransformableImage(file('d.HEIC'), true)).toBe(true);
    expect(isTransformableImage({ name: 'e.png', kind: 'directory' } as EntrySummary)).toBe(false);
  });

  it('sends the colour handling only when one is chosen', () => {
    const form = { ...DEFAULT_FORM, format: 'avif' as const };

    expect(transformOf(form)?.color).toBeUndefined();
    expect(transformOf({ ...form, color: 'keep' })?.color).toBe('keep');
  });

  it('treats converting colours as a change of its own', () => {
    expect(transformOf({ ...DEFAULT_FORM, color: 'srgb' })?.color).toBe('srgb');
    expect(transformOf({ ...DEFAULT_FORM, color: 'keep' })).toBeUndefined();
  });

  it('asks what to do with an unaligned JPEG only when pixels are turned', () => {
    const form = { ...DEFAULT_FORM, turn: 'half' as const, unaligned: 'orientationTag' as const };

    expect(transformOf(form)?.unaligned).toBeUndefined();
    expect(transformOf({ ...form, rotatePixels: true })?.unaligned).toBe('orientationTag');
    const saved = transformOf({ ...form, rotatePixels: true });
    expect(saved && formFrom(saved).unaligned).toBe('orientationTag');
  });
});
