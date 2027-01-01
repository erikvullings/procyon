import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../api/fetch-mutator';
import type { EntrySummary } from '../../models';
import { createFileEditorController, type FileEditorState } from './file-editor-controller';

const entry: EntrySummary = {
  id: 'note',
  location: { providerId: 'local', uri: 'file:///tmp/note.json' },
  name: 'note.json',
  extension: 'json',
  kind: 'file',
  hidden: false,
  readOnly: false,
  metadataRevision: 1,
};

describe('file editor controller', () => {
  it('opens Markdown in source-editing mode before preview is toggled', async () => {
    const states: FileEditorState[] = [];
    const controller = createFileEditorController({
      client: {
        loadEditableFile: vi
          .fn()
          .mockResolvedValue({ content: '# Title', revision: 'r1', size: 7 }),
        saveEditableFile: vi.fn(),
      },
      entry: { ...entry, name: 'README.md', extension: 'md' },
      update: (state) => states.push(state),
    });

    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    expect(states.at(-1)).toMatchObject({ language: 'markdown', previewVisible: false });
    controller.dispose();
  });

  it('wraps Markdown lines by default, and keeps the last choice the person made', async () => {
    const store = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => void store.set(key, value),
    });
    try {
      const open = async (name: string, extension: string) => {
        const states: FileEditorState[] = [];
        const controller = createFileEditorController({
          client: {
            loadEditableFile: vi.fn().mockResolvedValue({ content: 'x', revision: 'r', size: 1 }),
            saveEditableFile: vi.fn(),
          },
          entry: { ...entry, name, extension },
          update: (state) => states.push(state),
        });
        await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
        return { controller, state: states.at(-1) };
      };
      const md = await open('README.md', 'md');
      expect(md.state).toMatchObject({ lineWrap: true });
      md.controller.dispose();
      const json = await open('note.json', 'json');
      expect(json.state).toMatchObject({ lineWrap: false });
      json.controller.dispose();
      store.set('fm-editor-line-wrap', '0');
      const off = await open('README.md', 'md');
      expect(off.state).toMatchObject({ lineWrap: false });
      off.controller.dispose();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('saves a Windows-1252 CRLF file back as it was, and converts it to UTF-8 on request', async () => {
    const states: FileEditorState[] = [];
    const client = {
      loadEditableFile: vi.fn().mockResolvedValue({
        content: 'caf\u00e9\n',
        revision: 'r1',
        size: 6,
        encoding: 'windows-1252',
        lineEnding: 'crlf',
        byteOrderMark: false,
      }),
      saveEditableFile: vi
        .fn()
        .mockResolvedValue({ revision: 'r2', size: 7, overwroteConflict: false }),
    };
    const controller = createFileEditorController({
      client,
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    expect(states.at(-1)).toMatchObject({ encoding: 'windows-1252', lineEnding: 'crlf' });
    controller.setContent('caf\u00e9!\n');
    await controller.save();
    expect(client.saveEditableFile).toHaveBeenLastCalledWith(
      expect.objectContaining({
        encoding: 'windows-1252',
        lineEnding: 'crlf',
        byteOrderMark: false,
      }),
    );
    await controller.saveAsUtf8();
    expect(client.saveEditableFile).toHaveBeenLastCalledWith(
      expect.objectContaining({ encoding: 'utf-8', lineEnding: 'crlf', byteOrderMark: false }),
    );
    expect(states.at(-1)).toMatchObject({ encoding: 'utf-8', byteOrderMark: false });
    controller.dispose();
  });

  it('re-reads the file in a picked encoding, but only while nothing is unsaved', async () => {
    const states: FileEditorState[] = [];
    const client = {
      loadEditableFile: vi.fn().mockResolvedValue({
        content: 'x',
        revision: 'r1',
        size: 1,
        encoding: 'utf-8',
        lineEnding: 'lf',
        byteOrderMark: false,
      }),
      saveEditableFile: vi.fn(),
    };
    const controller = createFileEditorController({
      client,
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    controller.setContent('edited');
    await controller.setEncoding('shift_jis');
    expect(client.loadEditableFile).toHaveBeenCalledTimes(1);
    controller.dispose();
  });

  it('toggles the GeoJSON map editor without touching the content or the dirty flag', async () => {
    const states: FileEditorState[] = [];
    const controller = createFileEditorController({
      client: {
        loadEditableFile: vi
          .fn()
          .mockResolvedValue({ content: '{"a":1}', revision: 'r1', size: 7 }),
        saveEditableFile: vi.fn(),
      },
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    controller.toggleMapMode();
    expect(states.at(-1)).toMatchObject({ mapMode: true, dirty: false, content: '{"a":1}' });
    controller.toggleMapMode();
    expect(states.at(-1)).toMatchObject({ mapMode: false });
    controller.dispose();
  });

  it('tracks dirtiness, formats JSON, and saves with the loaded revision', async () => {
    const states: FileEditorState[] = [];
    const client = {
      loadEditableFile: vi.fn().mockResolvedValue({ content: '{"a":1}', revision: 'r1', size: 7 }),
      saveEditableFile: vi
        .fn()
        .mockResolvedValue({ revision: 'r2', size: 13, overwroteConflict: false }),
    };
    const controller = createFileEditorController({
      client,
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    controller.formatJson();
    expect(states.at(-1)).toMatchObject({ dirty: true, content: '{\n  "a": 1\n}\n' });
    await controller.save();
    expect(client.saveEditableFile).toHaveBeenCalledWith(
      expect.objectContaining({ expectedRevision: 'r1' }),
    );
    expect(states.at(-1)).toMatchObject({ dirty: false, revision: 'r2' });
  });

  it('requires a close decision when dirty and exposes revision conflicts', async () => {
    const states: FileEditorState[] = [];
    const client = {
      loadEditableFile: vi.fn().mockResolvedValue({ content: '{}', revision: 'r1', size: 2 }),
      saveEditableFile: vi.fn().mockRejectedValue(
        new ApiError(409, {
          code: 'fileRevisionConflict',
          message: 'The file changed after it was loaded.',
        }),
      ),
    };
    const controller = createFileEditorController({
      client,
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    controller.setContent('{"x":1}');
    expect(controller.requestClose()).toBe(false);
    await controller.save();
    expect(states.at(-1)).toMatchObject({ conflict: true, dirty: true });
  });

  it('localizes binary-file load failures', async () => {
    const states: FileEditorState[] = [];
    const controller = createFileEditorController({
      client: {
        loadEditableFile: vi.fn().mockRejectedValue(
          new ApiError(400, {
            code: 'invalidRequest',
            message: 'binary files cannot be edited in-app; use the external editor',
            details: { reason: 'editorBinaryFile' },
          }),
        ),
        saveEditableFile: vi.fn(),
      },
      entry,
      update: (state) => states.push(state),
    });

    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('error'));
    expect(states.at(-1)).toMatchObject({
      status: 'error',
      message: 'Binary files cannot be edited in Procyon.',
    });
    controller.dispose();
  });
});

describe('editor links (task 0271)', () => {
  const entry = {
    id: 'e',
    name: 'log.txt',
    extension: 'txt',
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
    location: { providerId: 'local', uri: 'file:///log.txt' },
  } as const;

  function create(initialLine?: number) {
    const states: FileEditorState[] = [];
    const controller = createFileEditorController({
      client: {
        loadEditableFile: vi.fn().mockResolvedValue({
          content: 'first\nsee /tmp/a.txt:3 here\nthird',
          revision: 'r1',
        }),
        saveEditableFile: vi.fn(),
      },
      entry,
      ...(initialLine === undefined ? {} : { initialLine }),
      update: (state) => states.push(state),
    });
    return { controller, states };
  }

  it('selects the requested line when the file opens', async () => {
    const { states } = create(2);
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    const ready = states.at(-1);
    expect(ready?.status === 'ready' && ready.initialSelection).toEqual({ from: 6, to: 27 });
  });

  it('has no initial selection without a line or for a line past the end', async () => {
    for (const line of [undefined, 99]) {
      const { states } = create(line);
      await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
      const ready = states.at(-1);
      expect(ready?.status === 'ready' && ready.initialSelection).toBeFalsy();
    }
  });

  it('reports the path under the caret', async () => {
    const { controller, states } = create();
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    controller.setCursor(12);
    expect(controller.linkAtCursor()).toMatchObject({ kind: 'path', path: '/tmp/a.txt', line: 3 });
    controller.setCursor(1);
    expect(controller.linkAtCursor()).toBeUndefined();
  });

  const loadedFile = {
    content: 'a  \nb',
    revision: 'r1',
    size: 4,
    encoding: 'utf-8',
    lineEnding: 'lf',
    byteOrderMark: false,
  };

  it('applies .editorconfig to the indentation and to what is saved', async () => {
    const states: FileEditorState[] = [];
    const client = {
      loadEditableFile: vi.fn().mockResolvedValue({
        ...loadedFile,
        editorConfig: {
          indentStyle: 'space',
          indentSize: 2,
          endOfLine: 'crlf',
          insertFinalNewline: true,
          trimTrailingWhitespace: true,
        },
      }),
      saveEditableFile: vi
        .fn()
        .mockResolvedValue({ revision: 'r2', size: 6, overwroteConflict: false }),
    };
    const controller = createFileEditorController({
      client,
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    expect(states.at(-1)).toMatchObject({ indentation: { useTabs: false, width: 2 } });
    await controller.save();
    expect(client.saveEditableFile).toHaveBeenCalledWith(
      expect.objectContaining({ content: 'a\nb\n', lineEnding: 'crlf' }),
    );
    expect(states.at(-1)).toMatchObject({ content: 'a\nb\n', dirty: false });
    controller.dispose();
  });

  it('keeps what is typed while a save is in flight, and does not report it saved', async () => {
    const states: FileEditorState[] = [];
    let finish = (): void => {};
    const client = {
      loadEditableFile: vi.fn().mockResolvedValue(loadedFile),
      saveEditableFile: vi.fn().mockImplementation(
        () =>
          new Promise((resolve) => {
            finish = () => resolve({ revision: 'r2', size: 1, overwroteConflict: false });
          }),
      ),
    };
    const controller = createFileEditorController({
      client,
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    controller.setContent('first');
    const saved = controller.save();
    controller.setContent('first and more');
    finish();
    await expect(saved).resolves.toBe(false);
    expect(states.at(-1)).toMatchObject({
      content: 'first and more',
      savedContent: 'first',
      revision: 'r2',
      dirty: true,
      saving: false,
    });
    controller.dispose();
  });

  it('flags a file above 5 MB and renders its preview only on demand', async () => {
    const states: FileEditorState[] = [];
    const controller = createFileEditorController({
      client: {
        loadEditableFile: vi
          .fn()
          .mockResolvedValue({ ...loadedFile, content: '# Big', size: 6 * 1024 * 1024 }),
        saveEditableFile: vi.fn(),
      },
      entry: { ...entry, name: 'big.md', extension: 'md' },
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    expect(states.at(-1)).toMatchObject({ large: true });
    expect(states.at(-1)).not.toHaveProperty('previewHtml');
    controller.togglePreview();
    expect(states.at(-1)).toHaveProperty('previewHtml');
    controller.dispose();
  });

  it('moves to the copy made with Save As, never pairing its revision with the original', async () => {
    const states: FileEditorState[] = [];
    const destination = 'file:///tmp/my%20copy.json';
    const client = {
      loadEditableFile: vi.fn().mockResolvedValue({ content: '{}', revision: 'r1', size: 2 }),
      saveEditableFile: vi
        .fn()
        .mockRejectedValueOnce({ code: 'fileRevisionConflict' })
        .mockResolvedValueOnce({ revision: 'copy-1', size: 3 })
        .mockResolvedValueOnce({ revision: 'copy-2', size: 4 }),
    };
    const controller = createFileEditorController({
      client,
      entry,
      update: (state) => states.push(state),
    });
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('ready'));
    controller.setContent('{1}');
    await controller.save();
    expect(states.at(-1)).toMatchObject({ conflict: true });

    await controller.save(false, destination);
    expect(states.at(-1)).toMatchObject({
      dirty: false,
      conflict: false,
      revision: 'copy-1',
      entry: { name: 'my copy.json', location: { uri: destination } },
    });

    controller.setContent('{12}');
    await controller.save();
    const last = client.saveEditableFile.mock.lastCall?.[0];
    expect(last).toMatchObject({
      location: { uri: destination },
      expectedRevision: 'copy-1',
    });
    expect(last).not.toHaveProperty('destination');
    controller.dispose();
  });
});
