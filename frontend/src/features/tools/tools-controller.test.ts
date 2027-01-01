import { describe, expect, it, vi } from 'vitest';

import { createSessionHistory } from './clipboard-history';
import { createToolsController, saveable, type ToolsClient, toolOutput } from './tools-controller';

const folder = { providerId: 'local', uri: 'file:///work' };
const notes = { providerId: 'local', uri: 'file:///notes' };

function setup(overrides: Partial<ToolsClient> = {}) {
  const created = new Map<string, string>();
  const client: ToolsClient = {
    createFileWithContent: vi.fn((location, data) => {
      created.set(location.uri, atob(data));
      return Promise.resolve();
    }),
    readOsClipboardFiles: () => Promise.resolve([]),
    watchesClipboard: false,
    readClipboardHistory: () => Promise.resolve(null),
    clearClipboardHistory: () => Promise.resolve(),
    getNotesSetup: () => Promise.resolve({ root: notes, rootExists: true }),
    generateVaultPassword: vi.fn((options) => Promise.resolve('p'.repeat(options.length))),
    copyVaultSecret: vi.fn(() => Promise.resolve()),
    clearVaultSecret: vi.fn(() => Promise.resolve()),
    ...overrides,
  };
  const controller = createToolsController({
    client,
    folder,
    redraw: () => {},
    now: () => new Date(2027, 0, 2, 3, 4, 5),
    history: createSessionHistory(),
  });
  return { controller, created, client };
}

const clipboard = (text: string) => ({ readText: () => Promise.resolve(text) }) as Clipboard;

describe('tools controller', () => {
  it('follows the newest recorded entry without discarding an edit', async () => {
    const recorded = (id: number, text: string) =>
      ({ id, capturedAt: id, kind: 'text', text }) as const;
    let entries = [recorded(1, 'one')];
    let revision = 1;
    const { controller } = setup({
      watchesClipboard: true,
      readClipboardHistory: (known) =>
        Promise.resolve(known === revision ? null : { revision, current: true, entries }),
    });
    await controller.readClipboard();
    expect(controller.state.clipboard).toEqual({ kind: 'text', text: 'one' });

    entries = [recorded(2, 'two'), ...entries];
    revision = 2;
    await controller.refreshHistory();
    expect(controller.state.clipboard).toEqual({ kind: 'text', text: 'two' });

    await controller.update({ clipboard: { kind: 'text', text: 'two, edited' } });
    entries = [recorded(3, 'three'), ...entries];
    revision = 3;
    await controller.refreshHistory();
    expect(controller.state.clipboard).toEqual({ kind: 'text', text: 'two, edited' });
    expect(controller.state.history).toHaveLength(3);
  });

  it('transforms the input with the selected tool', async () => {
    const { controller } = setup();
    await controller.select('base64');
    expect(toolOutput(controller.state)).toBeUndefined();

    await controller.update({ input: { kind: 'text', text: 'hi' } });
    expect(toolOutput(controller.state)).toEqual({ kind: 'text', text: 'aGk=' });

    await controller.update({ direction: 'decode', input: { kind: 'text', text: 'iVBORw==' } });
    expect(toolOutput(controller.state)).toMatchObject({ kind: 'image', mime: 'image/png' });
    expect(saveable(controller.state)?.suggestedName).toBe('output.png');

    await controller.update({ input: { kind: 'text', text: '!!' } });
    expect(toolOutput(controller.state)).toEqual({ kind: 'invalid' });
    expect(saveable(controller.state)).toBeUndefined();
  });

  it('hashes the input and makes a UUID when that tool is opened', async () => {
    const { controller } = setup();
    await controller.update({ input: { kind: 'text', text: 'abc' } });
    await controller.select('hash');
    expect(controller.state.hashes).toHaveLength(3);

    await controller.select('uuid');
    expect(controller.state.uuid).toMatch(/^[0-9a-f-]{36}$/u);
  });

  it('saves the clipboard text as a file under the typed or suggested name', async () => {
    const { controller, created } = setup();
    await controller.readClipboard(clipboard('copied'));

    await expect(controller.save()).resolves.toEqual({ saved: 'clipboard.txt' });
    await controller.update({ fileName: 'my note.md' });
    await expect(controller.save()).resolves.toEqual({ saved: 'my note.md' });

    expect(created.get('file:///work/clipboard.txt')).toBe('copied');
    expect(created.get('file:///work/my%20note.md')).toBe('copied');
  });

  it('says so when the name is taken', async () => {
    const { controller } = setup({
      createFileWithContent: () =>
        Promise.reject(Object.assign(new Error('exists'), { code: 'destinationAlreadyExists' })),
    });
    await controller.readClipboard(clipboard('copied'));
    await expect(controller.save()).resolves.toEqual({ problem: 'exists' });
  });

  it('saves the clipboard as a note in the notes folder', async () => {
    const { controller, created } = setup();
    await controller.readClipboard(clipboard('# idea'));

    await expect(controller.saveNote()).resolves.toEqual({
      saved: 'clipboard-2027-01-02-030405.md',
    });
    expect(created.get('file:///notes/clipboard-2027-01-02-030405.md')).toBe('# idea');
  });

  it('needs a notes folder for a note', async () => {
    const { controller, client } = setup({
      getNotesSetup: () => Promise.resolve({ rootExists: false }),
    });
    await controller.readClipboard(clipboard('x'));
    await expect(controller.saveNote()).resolves.toEqual({ problem: 'noNotesFolder' });
    expect(client.createFileWithContent).not.toHaveBeenCalled();
  });

  it('lists copied files and offers nothing to save', async () => {
    const { controller } = setup({
      readOsClipboardFiles: () => Promise.resolve([{ providerId: 'local', uri: 'file:///a' }]),
    });
    await controller.readClipboard(clipboard('ignored'));
    expect(controller.state.clipboard).toEqual({ kind: 'files', names: ['file:///a'] });
    expect(saveable(controller.state)).toBeUndefined();
  });

  it('saves once when clicked twice', async () => {
    const { controller, client } = setup();
    await controller.readClipboard(clipboard('x'));
    await Promise.all([controller.save(), controller.save()]);
    expect(client.createFileWithContent).toHaveBeenCalledTimes(1);
  });

  it('keeps what was typed while a file was still loading, and refuses a huge file', async () => {
    const { controller } = setup();
    const loading = controller.loadFile(new File(['from file'], 'a.txt'));
    await controller.update({ input: { kind: 'text', text: 'typed' } });
    await loading;
    expect(controller.state.input).toEqual({ kind: 'text', text: 'typed' });

    const huge = { size: 11 * 1024 * 1024, name: 'big' } as File;
    await expect(controller.loadFile(huge)).resolves.toBe(false);
  });

  it('stays silent when the read on opening is refused', async () => {
    const { controller } = setup();
    await controller.readClipboard(
      { readText: () => Promise.reject(new Error('denied')) } as Clipboard,
      { quiet: true },
    );
    expect(controller.state.clipboardRefused).toBe(false);
  });

  it('generates a password of the chosen shape and copies it as a secret', async () => {
    const { controller, client } = setup();
    await controller.select('password');
    expect(controller.state.password).toBe('p'.repeat(20));

    await controller.setPasswordOptions({ length: 8, avoidLookAlikes: true });
    expect(client.generateVaultPassword).toHaveBeenLastCalledWith(
      expect.objectContaining({ length: 8, avoidLookAlikes: true, symbols: true }),
    );
    expect(controller.state.password).toBe('p'.repeat(8));

    await expect(controller.copyPassword()).resolves.toBe(true);
    expect(client.copyVaultSecret).toHaveBeenCalledWith('p'.repeat(8));
    expect(saveable(controller.state)).toBeUndefined();
  });

  it('shows why there is no password', async () => {
    const { controller } = setup({
      generateVaultPassword: () => Promise.reject(new Error('needs HTTPS')),
    });
    await controller.select('password');
    expect(controller.state.password).toBe('');
    expect(controller.state.passwordError).toBe('needs HTTPS');
    await expect(controller.copyPassword()).resolves.toBe(false);

    await controller.setPasswordOptions({
      lowercase: false,
      uppercase: false,
      digits: false,
      symbols: false,
    });
    expect(controller.state.passwordError).toContain('at least one kind');
  });

  it('remembers that the host refused to read the clipboard', async () => {
    const { controller } = setup();
    await controller.readClipboard({
      readText: () => Promise.reject(new Error('denied')),
    } as Clipboard);
    expect(controller.state.clipboardRefused).toBe(true);
  });
});
