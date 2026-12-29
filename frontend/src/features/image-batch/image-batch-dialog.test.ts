import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Location } from '../../models';
import { ImageBatchDialog, type ImageBatchRequest } from './image-batch-dialog';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const folder = { uri: 'mock:///other' } as Location;
const files = [{ location: { uri: 'mock:///a.jpg' } as Location, name: 'a.jpg' }];

function open(request: ImageBatchRequest) {
  const onRun = vi.fn();
  m.mount(root, {
    view: () =>
      m(ImageBatchDialog, {
        request,
        presets: [],
        onRun,
        onSavePreset: vi.fn(),
        onCancel: vi.fn(),
      }),
  });
  m.redraw.sync();
  return onRun;
}

const formats = (): string[] =>
  [...document.querySelectorAll('option')].map((option) => option.value);

function choose(value: string): void {
  const select = [...document.querySelectorAll('select')].find((candidate) =>
    [...candidate.options].some((option) => option.value === value),
  );
  if (select === undefined) throw new Error(`no option "${value}"`);
  select.value = value;
  select.dispatchEvent(new Event('change', { bubbles: true }));
  m.redraw.sync();
}

function click(text: string): void {
  const element = [...document.querySelectorAll<HTMLElement>('button, .fm-tick-row')].find(
    (candidate) => candidate.textContent?.trim() === text,
  );
  if (element === undefined) throw new Error(`nothing labelled "${text}"`);
  element.click();
  m.redraw.sync();
}

describe('ImageBatchDialog', () => {
  it('offers HEIC only where the host can write it', () => {
    open({ files });
    expect(formats()).toContain('avif');
    expect(formats()).not.toContain('heic');

    m.mount(root, null);
    open({ files, heic: true });
    expect(formats()).toContain('heic');
  });

  it('writes beside the originals unless the other folder is chosen', () => {
    const onRun = open({ files, otherFolder: folder });
    choose('avif');

    click('Run');
    expect(onRun).toHaveBeenLastCalledWith(expect.objectContaining({ format: 'avif' }), undefined);

    click('Write to the other pane’s folder');
    click('Run');
    expect(onRun).toHaveBeenLastCalledWith(expect.objectContaining({ format: 'avif' }), folder);
  });

  it('asks what to do with unaligned JPEGs once pixels are to be turned', () => {
    open({ files });
    choose('half');
    expect(formats()).not.toContain('orientationTag');

    click('Turn the pixels, not just the orientation tag (lossless for JPEG where possible)');
    expect(formats()).toContain('orientationTag');
  });
});
