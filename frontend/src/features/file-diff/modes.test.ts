import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FileDiffResult, Location } from '../../models';
import { type FileDiffClient, FileDiffDialog, type FileDiffRequest } from './file-diff-dialog';

const at = (name: string): Location => ({ providerId: 'local', uri: `mock:///${name}` });
const named = (name: string) => ({ name, location: at(name) });
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
let root: HTMLElement;

afterEach(() => {
  m.mount(root, null);
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

const compared = (overrides: Partial<FileDiffResult>): FileDiffResult => ({
  outcome: 'binary',
  leftSize: 64,
  rightSize: 64,
  identical: false,
  sizeLimitBytes: 1,
  lineLimit: 1,
  rows: [],
  changeStarts: [],
  changeLengths: [],
  totalRows: 0,
  ...overrides,
});

async function open(
  request: FileDiffRequest,
  files: Record<string, string>,
  overrides: Partial<FileDiffClient> = {},
) {
  const bytes = (location: Location) => new TextEncoder().encode(files[location.uri] ?? '');
  const client: FileDiffClient = {
    diffFiles: vi.fn().mockResolvedValue(compared({ outcome: 'text' })),
    diffRows: vi.fn(),
    closeDiff: vi.fn(),
    readFileRange: vi.fn(async ({ location, offset, length }) => {
      const all = bytes(location);
      const data = Array.from(all.slice(offset, offset + length));
      return { data, offset, length: data.length, eof: offset + length >= all.length };
    }),
    loadEditableFile: vi.fn(async ({ location }) => ({
      content: files[location.uri] ?? '',
      revision: 'r1',
      size: 1,
      encoding: 'utf-8',
      lineEnding: 'lf' as const,
      byteOrderMark: false,
    })),
    saveEditableFile: vi.fn().mockResolvedValue({ revision: 'r2' }),
    ...overrides,
  };
  root = document.createElement('div');
  document.body.append(root);
  let current: FileDiffRequest | undefined;
  m.mount(root, {
    view: () => m(FileDiffDialog, { request: current, client, onClose: vi.fn() }),
  });
  const step = async () => {
    for (let round = 0; round < 3; round++) {
      m.redraw.sync();
      await settle();
    }
    m.redraw.sync();
  };
  await step();
  current = request;
  await step();
  const click = async (selector: string) => {
    const button = root.querySelector<HTMLButtonElement>(selector);
    expect(button, selector).not.toBeNull();
    button?.click();
    await step();
  };
  const summary = () => root.querySelector('.fm-diff-summary')?.textContent;
  return { client, click, step, summary };
}

describe('binary comparison', () => {
  it('marks differing bytes and jumps to the next differing row', async () => {
    const left = `${'a'.repeat(40)}b${'a'.repeat(23)}`;
    const files = { 'mock:///a.bin': 'a'.repeat(64), 'mock:///b.bin': left };
    const diffFiles = vi
      .fn()
      .mockResolvedValueOnce(compared({ firstDifferenceOffset: 40 }))
      .mockResolvedValueOnce(compared({ firstDifferenceOffset: null }));
    const view = await open({ left: named('a.bin'), right: named('b.bin') }, files, { diffFiles });
    const marked = [...root.querySelectorAll('.fm-hex-current mark')].map(
      (mark) => mark.textContent,
    );
    expect(marked).toEqual(['61', 'a', '62', 'b']);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'F7' }));
    await view.step();
    expect(diffFiles).toHaveBeenLastCalledWith(
      at('a.bin'),
      at('b.bin'),
      { fromOffset: 48 },
      expect.anything(),
    );
    expect(view.summary()).toContain('No differences after byte offset 40');
  });
});

describe('image comparison', () => {
  it('offers side by side, swipe, onion skin and difference views and lists the sizes', async () => {
    let urls = 0;
    vi.stubGlobal('URL', { createObjectURL: () => `blob:${urls++}`, revokeObjectURL: vi.fn() });
    const files = { 'mock:///a.png': 'one', 'mock:///b.png': 'three' };
    const view = await open({ left: named('a.png'), right: named('b.png') }, files, {
      diffFiles: vi.fn().mockResolvedValue(compared({ leftSize: 3, rightSize: 5 })),
    });
    expect(root.querySelectorAll('.fm-image-pair img')).toHaveLength(2);
    expect(root.querySelector('.fm-image-facts')?.textContent).toContain('File size');
    await view.click('[data-mode=swipe]');
    const upper = () => root.querySelectorAll<HTMLElement>('.fm-image-layer')[1];
    expect(upper()?.style.clipPath).toContain('50%');
    await view.click('[data-mode=onion]');
    expect(upper()?.style.opacity).toBe('0.5');
    await view.click('[data-mode=difference]');
    expect(upper()?.style.mixBlendMode).toBe('difference');
    await view.click('.fm-diff-content');
    expect(root.querySelector('.fm-hex-row')).not.toBeNull();
  });
});

describe('conflicts', () => {
  const conflicted = 'a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> topic\nz\n';

  it('resolves a block of a file with markers and saves the result', async () => {
    const view = await open({ conflicted: named('a.txt') }, { 'mock:///a.txt': conflicted });
    expect(view.summary()).toBe('Conflict 1 of 1');
    await view.click('.fm-use-theirs');
    expect(view.summary()).toBe('No unresolved conflicts.');
    await view.click('.fm-merge-save');
    expect(view.client.saveEditableFile).toHaveBeenCalledWith(
      expect.objectContaining({ content: 'a\nc\nz\n', expectedRevision: 'r1' }),
    );
  });

  it('merges two files with their base into the first', async () => {
    const files = {
      'mock:///base': 'a\nb\nc\nd\ne\n',
      'mock:///ours': 'a\nOURS\nc\nd\ne\n',
      'mock:///theirs': 'a\nTHEIRS\nc\nd\nE\n',
    };
    const view = await open(
      { left: named('ours'), right: named('theirs'), base: named('base') },
      files,
    );
    await view.click('.fm-diff-threeway');
    expect(view.summary()).toBe('Conflict 1 of 1');
    await view.click('.fm-use-both');
    await view.click('.fm-merge-save');
    expect(view.client.saveEditableFile).toHaveBeenCalledWith(
      expect.objectContaining({ location: at('ours'), content: 'a\nOURS\nTHEIRS\nc\nd\nE\n' }),
    );
  });
});
