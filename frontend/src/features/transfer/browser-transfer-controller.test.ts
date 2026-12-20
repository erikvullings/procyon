import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, Location, Operation } from '../../models';
import {
  type BrowserTransferDeps,
  collectDroppedItems,
  createBrowserTransferController,
  DOWNLOAD_CONFIRM_BYTES,
  type FsEntry,
} from './browser-transfer-controller';

const destination: Location = { providerId: 'local', uri: 'file:///dest' };

function entry(name: string, kind: 'file' | 'directory', size = 1): EntrySummary {
  return {
    id: name,
    name,
    kind,
    size,
    location: { providerId: 'local', uri: `file:///src/${name}` },
  } as unknown as EntrySummary;
}

function deps(overrides: Partial<BrowserTransferDeps> = {}) {
  const messages: string[] = [];
  const progress: string[] = [];
  const value: BrowserTransferDeps = {
    uploadFile: vi.fn(async () => ({}) as Operation),
    ensureDirectory: vi.fn(async (parent, path) => ({
      ...parent,
      uri: `${parent.uri}/${path.join('/')}`,
    })),
    downloadUrl: vi.fn(async () => '/file-url'),
    downloadZipUrl: vi.fn(async () => '/zip-url'),
    startBrowserDownload: vi.fn(),
    confirm: vi.fn(async () => true),
    notify: (message) => progress.push(message),
    report: (message) => messages.push(message),
    text: {
      uploading: (name, percent) => `up ${name} ${percent}`,
      uploaded: (count) => `done ${count}`,
      uploadFailed: (name, reason) => `failed ${name}: ${reason}`,
      confirmLarge: (size) => `big ${size}`,
      formatBytes: (bytes) => `${bytes}B`,
    },
    ...overrides,
  };
  return { value, messages, progress };
}

describe('uploadItems', () => {
  it('uploads plain files into the destination and creates each folder once', async () => {
    const { value, messages } = deps();
    const controller = createBrowserTransferController(value);

    await controller.uploadItems(
      [
        { file: new File(['a'], 'a.txt'), directories: [] },
        { file: new File(['b'], 'b.txt'), directories: ['tree', 'sub'] },
        { file: new File(['c'], 'c.txt'), directories: ['tree', 'sub'] },
      ],
      destination,
    );

    expect(value.ensureDirectory).toHaveBeenCalledTimes(1);
    expect(value.ensureDirectory).toHaveBeenCalledWith(destination, ['tree', 'sub']);
    const targets = vi.mocked(value.uploadFile).mock.calls.map(([dir]) => dir.uri);
    expect(targets).toEqual(['file:///dest', 'file:///dest/tree/sub', 'file:///dest/tree/sub']);
    expect(messages.at(-1)).toBe('done 3');
  });

  it('stops at the first failure and says which file broke', async () => {
    const uploadFile = vi
      .fn<BrowserTransferDeps['uploadFile']>()
      .mockResolvedValueOnce({} as Operation)
      .mockRejectedValueOnce(new Error('no space'));
    const { value, messages } = deps({ uploadFile });
    const controller = createBrowserTransferController(value);

    await controller.uploadItems(
      ['a', 'b', 'c'].map((name) => ({ file: new File(['x'], name), directories: [] })),
      destination,
    );

    expect(uploadFile).toHaveBeenCalledTimes(2);
    expect(messages.at(-1)).toBe('failed b: no space');
  });

  it('reports progress as a percentage', async () => {
    const uploadFile = vi.fn<BrowserTransferDeps['uploadFile']>(async (_dir, _file, options) => {
      options.onProgress?.(5, 10);
      return {} as Operation;
    });
    const { value, progress } = deps({ uploadFile });

    await createBrowserTransferController(value).uploadItems(
      [{ file: new File(['x'], 'a'), directories: [] }],
      destination,
    );

    expect(progress).toContain('up a 50');
  });
});

describe('download', () => {
  it('saves a single file directly and anything else as one ZIP', async () => {
    const { value } = deps();
    const controller = createBrowserTransferController(value);

    await controller.download([entry('a.txt', 'file')]);
    await controller.download([entry('a.txt', 'file'), entry('b.txt', 'file')]);
    await controller.download([entry('folder', 'directory')]);

    expect(vi.mocked(value.startBrowserDownload).mock.calls.map(([url]) => url)).toEqual([
      '/file-url',
      '/zip-url',
      '/zip-url',
    ]);
  });

  it('asks above 1 GB and downloads nothing when declined', async () => {
    const { value } = deps({ confirm: vi.fn(async () => false) });
    const controller = createBrowserTransferController(value);

    await controller.download([entry('big.bin', 'file', DOWNLOAD_CONFIRM_BYTES + 1)]);

    expect(value.confirm).toHaveBeenCalledWith(`big ${DOWNLOAD_CONFIRM_BYTES + 1}B`);
    expect(value.startBrowserDownload).not.toHaveBeenCalled();
  });

  it('does not ask for small selections and ignores the parent row', async () => {
    const { value } = deps();
    const controller = createBrowserTransferController(value);

    await controller.download([{ ...entry('..', 'directory'), id: 'fm:parent:x' } as EntrySummary]);
    expect(value.startBrowserDownload).not.toHaveBeenCalled();

    await controller.download([entry('a', 'file', 10)]);
    expect(value.confirm).not.toHaveBeenCalled();
  });
});

describe('collectDroppedItems', () => {
  function file(name: string): FsEntry {
    return {
      isFile: true,
      isDirectory: false,
      name,
      file: (ok) => ok(new File(['x'], name)),
    };
  }
  function directory(name: string, children: FsEntry[]): FsEntry {
    // Delivers the children in two batches, then an empty one, like a real reader.
    return {
      isFile: false,
      isDirectory: true,
      name,
      createReader: () => {
        const batches = [children.slice(0, 1), children.slice(1), []];
        return { readEntries: (ok) => ok(batches.shift() ?? []) };
      },
    };
  }
  function transfer(entries: FsEntry[]): Pick<DataTransfer, 'items' | 'files'> {
    return {
      files: [] as unknown as FileList,
      items: entries.map((e) => ({
        kind: 'file',
        webkitGetAsEntry: () => e,
        getAsFile: () => null,
      })) as unknown as DataTransferItemList,
    };
  }

  it('keeps folder structure and reads every batch', async () => {
    const items = await collectDroppedItems(
      transfer([
        file('top.txt'),
        directory('tree', [file('a'), directory('sub', [file('b')]), file('c')]),
      ]),
    );

    expect(items.map((i) => [...i.directories, i.file.name].join('/')).sort()).toEqual([
      'top.txt',
      'tree/a',
      'tree/c',
      'tree/sub/b',
    ]);
  });

  it('falls back to plain files when the entry API is missing', async () => {
    const plain = new File(['x'], 'plain.txt');
    const items = await collectDroppedItems({
      files: [plain] as unknown as FileList,
      items: [{ kind: 'file', getAsFile: () => plain }] as unknown as DataTransferItemList,
    });

    expect(items).toEqual([{ file: plain, directories: [] }]);
  });
});

describe('hasOsFiles', () => {
  it('is true only for a drag that carries files', () => {
    const controller = createBrowserTransferController(deps().value);

    expect(controller.hasOsFiles({ types: ['Files'] } as unknown as DataTransfer)).toBe(true);
    expect(
      controller.hasOsFiles({ types: ['application/x-fm-locations'] } as unknown as DataTransfer),
    ).toBe(false);
    expect(controller.hasOsFiles(null)).toBe(false);
  });
});
