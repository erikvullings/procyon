import { describe, expect, it, vi } from 'vitest';
import {
  createHttpTerminalClient,
  type TerminalSocket,
  terminalSocketUrl,
} from './http-terminal-client';
import type { TerminalEvent } from './terminal-client';

class FakeSocket implements TerminalSocket {
  binaryType: BinaryType = 'blob';
  onopen: (() => void) | null = null;
  onmessage: ((event: { readonly data: unknown }) => void) | null = null;
  onclose: (() => void) | null = null;
  readonly sent: (string | Uint8Array)[] = [];
  closed = false;
  constructor(readonly url: string) {}
  send(data: string | Uint8Array): void {
    this.sent.push(data);
  }
  close(): void {
    this.closed = true;
  }
  reply(message: object): void {
    this.onmessage?.({ data: JSON.stringify(message) });
  }
}

const location = { providerId: 'local', uri: 'file:///home/demo' };

async function opened(token?: string) {
  const sockets: FakeSocket[] = [];
  const client = createHttpTerminalClient({
    createSocket: (url) => {
      const socket = new FakeSocket(url);
      sockets.push(socket);
      return socket;
    },
    token: async () => token,
  });
  const events: TerminalEvent[] = [];
  const id = client.open(location, 80, 24, (event) => events.push(event), true);
  await vi.waitFor(() => expect(sockets).toHaveLength(1));
  const socket = sockets[0] as FakeSocket;
  socket.onopen?.();
  return { client, socket, events, id };
}

describe('the browser terminal client', () => {
  it('opens a shell, then carries input, output and resizes', async () => {
    const { client, socket, events, id } = await opened('short-lived');
    expect(socket.url).toContain('/api/v1/terminal?token=short-lived');
    expect(socket.binaryType).toBe('arraybuffer');
    expect(JSON.parse(socket.sent[0] as string)).toEqual({
      type: 'open',
      location,
      columns: 80,
      rows: 24,
      shellIntegration: true,
    });
    socket.reply({ type: 'opened' });
    const session = await id;

    socket.onmessage?.({ data: Uint8Array.from([104, 105]).buffer });
    await client.write(session, Uint8Array.from([108, 115]));
    await client.resize(session, 100, 30);
    await expect(client.close(session)).resolves.toBe(true);

    expect(events).toEqual([{ type: 'output', data: [104, 105] }]);
    expect(socket.sent[1]).toEqual(Uint8Array.from([108, 115]));
    expect(socket.sent.slice(2).map((data) => JSON.parse(data as string))).toEqual([
      { type: 'resize', columns: 100, rows: 30 },
      { type: 'close' },
    ]);
  });

  it('reports the end of a shell once, whether it exits or the connection drops', async () => {
    const { client, socket, events, id } = await opened();
    socket.reply({ type: 'opened' });
    const session = await id;
    socket.reply({ type: 'exited' });
    socket.onclose?.();
    expect(events).toEqual([{ type: 'exited' }]);
    await expect(client.close(session)).resolves.toBe(false);

    const dropped = await opened();
    dropped.socket.reply({ type: 'opened' });
    await dropped.id;
    dropped.socket.onclose?.();
    expect(dropped.events).toEqual([{ type: 'exited' }]);
  });

  it('detaches by closing the socket, not the shell, and says nothing more', async () => {
    const { client, socket, events, id } = await opened();
    socket.reply({ type: 'opened' });
    const session = await id;

    client.detach?.(session);
    socket.onclose?.();

    expect(socket.closed).toBe(true);
    expect(socket.sent).toHaveLength(1);
    expect(events).toEqual([]);
    await expect(client.close(session)).resolves.toBe(false);
  });

  it('rejects when the server refuses the shell', async () => {
    const { socket, id } = await opened();
    socket.reply({ type: 'error', message: 'outside the accessible roots' });
    await expect(id).rejects.toThrow('outside the accessible roots');
    expect(socket.closed).toBe(true);
  });

  it('has no assistant', async () => {
    const client = createHttpTerminalClient();
    expect(client.hasAssistant).toBe(false);
    await expect(client.assist({} as never)).rejects.toThrow();
    await expect(client.assistClose('any')).resolves.toBeUndefined();
  });

  it('connects to the server the REST calls go to', () => {
    expect(terminalSocketUrl('', 'http://localhost:5180/', undefined)).toBe(
      'ws://localhost:5180/api/v1/terminal',
    );
    expect(terminalSocketUrl('https://files.example.com', 'http://localhost/', 't')).toBe(
      'wss://files.example.com/api/v1/terminal?token=t',
    );
  });
});
