// @vitest-environment jsdom
import { type ITerminalAddon, Terminal } from '@xterm/xterm';
import { describe, expect, it, vi } from 'vitest';
import {
  loadTextAddons,
  terminalLinkOpener,
  terminalOptions,
  useWebglRenderer,
} from './terminal-setup';

const options = () =>
  terminalOptions({
    fontSize: 13,
    fontFamily: '',
    theme: {},
    scrollback: 10_000,
    openLink: () => undefined,
  });

const written = (terminal: Terminal, text: string) =>
  new Promise<void>((resolve) => terminal.write(text, resolve));

const row = (terminal: Terminal, index: number) =>
  terminal.buffer.active.getLine(index)?.translateToString(true);

describe('terminal options', () => {
  it('leaves a bare line feed in its column, as a PTY expects', async () => {
    const terminal = new Terminal(options());
    await written(terminal, 'abc\ndef\r\nghi');
    expect([row(terminal, 0), row(terminal, 1), row(terminal, 2)]).toEqual([
      'abc',
      '   def',
      'ghi',
    ]);
    terminal.dispose();
  });

  it('keeps the configured number of lines', async () => {
    const terminal = new Terminal({ ...options(), rows: 5, scrollback: 20 });
    await written(terminal, 'line\r\n'.repeat(100));
    expect(terminal.buffer.active.length).toBe(25);
    expect(options().scrollback).toBe(10_000);
    terminal.dispose();
  });

  it('measures emoji as two cells with unicode 11', async () => {
    const terminal = new Terminal(options());
    loadTextAddons(terminal, () => undefined);
    await written(terminal, '🚀x');
    expect(terminal.unicode.activeVersion).toBe('11');
    expect(terminal.buffer.active.cursorX).toBe(3);
    terminal.dispose();
  });
});

describe('terminal links', () => {
  const click = (init: MouseEventInit) => new MouseEvent('click', init);

  it('opens only with the platform modifier, and only web addresses', () => {
    const open = vi.fn();
    const mac = terminalLinkOpener(true, open);
    mac(click({}), 'https://example.com');
    mac(click({ ctrlKey: true }), 'https://example.com');
    mac(click({ metaKey: true }), 'javascript:alert(1)');
    mac(click({ metaKey: true }), 'file:///etc/passwd');
    expect(open).not.toHaveBeenCalled();
    mac(click({ metaKey: true }), 'https://example.com');
    terminalLinkOpener(false, open)(click({ ctrlKey: true }), 'http://example.org');
    expect(open.mock.calls).toEqual([['https://example.com'], ['http://example.org']]);
  });
});

describe('webgl renderer', () => {
  const fake = () => {
    let lost: () => void = () => undefined;
    const addon = {
      activate: () => undefined,
      dispose: vi.fn(),
      onContextLoss: (listener: () => void) => {
        lost = listener;
        return { dispose: () => undefined };
      },
    };
    return { addon, lose: () => lost() };
  };

  it('falls back to the DOM renderer when the context is lost', () => {
    const { addon, lose } = fake();
    const loaded: ITerminalAddon[] = [];
    expect(useWebglRenderer({ loadAddon: (a) => loaded.push(a) }, () => addon)).toBe(true);
    expect(loaded).toEqual([addon]);
    lose();
    expect(addon.dispose).toHaveBeenCalledOnce();
  });

  it('keeps the DOM renderer when WebGL is unavailable', () => {
    const { addon } = fake();
    const terminal = {
      loadAddon: () => {
        throw new Error('WebGL2 not supported');
      },
    };
    expect(useWebglRenderer(terminal, () => addon)).toBe(false);
    expect(addon.dispose).toHaveBeenCalledOnce();
  });
});
