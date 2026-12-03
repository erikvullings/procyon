import { afterEach, describe, expect, it, vi } from 'vitest';

import type { EntryId, EntrySummary, Location } from '../../models';
import {
  type CopySelectionActionId,
  copySelectionToClipboard,
  selectionClipboardText,
  writeSystemClipboardText,
} from './copy-selection-actions';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  Reflect.deleteProperty(document, 'execCommand');
});

function location(uri: string): Location {
  return { providerId: 'local', uri };
}

function entry(name: string, uri: string): EntrySummary {
  return {
    id: name as EntryId,
    location: location(uri),
    name,
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

const activeDirectory = location('file:///workspace/project');
const selectedEntries = [
  entry('report one.md', 'file:///workspace/project/docs/report%20one.md'),
  entry('todo.txt', 'file:///workspace/project/todo.txt'),
];

describe('copy selection actions', () => {
  it.each<[CopySelectionActionId, string]>([
    ['core.copyName', 'report one.md\ntodo.txt'],
    ['core.copyPath', '/workspace/project/docs/report one.md\n/workspace/project/todo.txt'],
    ['core.copyRelativePath', 'docs/report one.md\ntodo.txt'],
  ])('formats %s for every selected entry', (actionId, expected) => {
    expect(selectionClipboardText(actionId, selectedEntries, activeDirectory)).toBe(expected);
  });

  it('writes Windows paths with a drive letter and backslashes, not as a URI path', () => {
    const directory = location('file:///C:/Users/me/Documents');
    const file = entry('a b.txt', 'file:///C:/Users/me/Documents/sub/a%20b.txt');
    expect(selectionClipboardText('core.copyPath', [file], directory)).toBe(
      'C:\\Users\\me\\Documents\\sub\\a b.txt',
    );
    expect(selectionClipboardText('core.copyRelativePath', [file], directory)).toBe('sub\\a b.txt');
  });

  it('writes a network share as a UNC path', () => {
    const file = entry('a.txt', 'file://server/share/dir/a.txt');
    expect(selectionClipboardText('core.copyPath', [file], location('file://server/share'))).toBe(
      '\\\\server\\share\\dir\\a.txt',
    );
  });

  it('copies a regular folder entry’s own full path', () => {
    const folder = {
      ...entry('docs', 'file:///workspace/project/docs'),
      kind: 'directory' as const,
    };
    expect(selectionClipboardText('core.copyPath', [folder], activeDirectory)).toBe(
      '/workspace/project/docs',
    );
  });

  it('formats the synthetic parent row against the active directory', () => {
    const parent: EntrySummary = {
      id: 'fm:parent:/workspace/project' as EntryId,
      location: location('/workspace/project'),
      name: '..',
      kind: 'directory',
      hidden: false,
      readOnly: true,
      metadataRevision: 0,
    };

    expect(selectionClipboardText('core.copyPath', [parent], activeDirectory)).toBe(
      '/workspace/project',
    );
    expect(selectionClipboardText('core.copyRelativePath', [parent], activeDirectory)).toBe('..');
  });

  it('writes the formatted multi-selection text through the supplied clipboard writer', async () => {
    const writeText = vi.fn<(text: string) => Promise<void>>().mockResolvedValue(undefined);

    await copySelectionToClipboard(
      'core.copyRelativePath',
      selectedEntries,
      activeDirectory,
      writeText,
    );

    expect(writeText).toHaveBeenCalledOnce();
    expect(writeText).toHaveBeenCalledWith('docs/report one.md\ntodo.txt');
  });

  it('returns no text and does not write when nothing is selected', async () => {
    const writeText = vi.fn<(text: string) => Promise<void>>().mockResolvedValue(undefined);

    expect(selectionClipboardText('core.copyPath', [], activeDirectory)).toBeUndefined();
    await expect(
      copySelectionToClipboard('core.copyPath', [], activeDirectory, writeText),
    ).resolves.toBe(false);
    expect(writeText).not.toHaveBeenCalled();
  });

  it('falls back when a WebView exposes but denies the modern Clipboard API', async () => {
    const writeText = vi.fn().mockRejectedValue(new DOMException('Denied', 'NotAllowedError'));
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const execCommand = vi.fn().mockReturnValue(true);
    Object.defineProperty(document, 'execCommand', {
      configurable: true,
      value: execCommand,
    });

    await expect(writeSystemClipboardText('grounded answer')).resolves.toBeUndefined();

    expect(writeText).toHaveBeenCalledWith('grounded answer');
    expect(execCommand).toHaveBeenCalledWith('copy');
    expect(document.querySelector('textarea')).toBeNull();
  });
});
