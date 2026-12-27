/**
 * The browser host's terminal (task 0515): one WebSocket per shell to `fm-server`, which only
 * serves it when the operator allows it. Output and input travel as binary frames, everything
 * else as JSON text frames. There is no terminal assistant over HTTP.
 */
import { desktopHostRequiredError, resolveBaseUrl } from '../fetch-mutator';
import { mediaTokenFor } from '../media-token';
import type { TerminalClient, TerminalEvent } from './terminal-client';

export const TERMINAL_PATH = '/api/v1/terminal';

/** What the browser sends as text frames. */
export type TerminalRequest =
  | {
      readonly type: 'open';
      readonly location: Parameters<TerminalClient['open']>[0];
      readonly columns: number;
      readonly rows: number;
      readonly shellIntegration: boolean;
    }
  | { readonly type: 'resize'; readonly columns: number; readonly rows: number }
  | { readonly type: 'close' };

/** What the server sends as text frames. */
export type TerminalReply =
  | { readonly type: 'opened' }
  | { readonly type: 'exited' }
  | { readonly type: 'error'; readonly message: string };

export interface TerminalSocket {
  binaryType: BinaryType;
  send(data: string | Uint8Array<ArrayBuffer>): void;
  close(): void;
  onopen: (() => void) | null;
  onmessage: ((event: { readonly data: unknown }) => void) | null;
  onclose: (() => void) | null;
}

/** `ws(s)://` for the server the REST calls go to. */
export function terminalSocketUrl(base: string, page: string, token: string | undefined): string {
  const url = new URL(TERMINAL_PATH, base.length > 0 ? base : page);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  if (token !== undefined) url.searchParams.set('token', token);
  return url.toString();
}

export interface HttpTerminalOptions {
  readonly createSocket?: (url: string) => TerminalSocket;
  /** A short-lived token for the socket's URL; `undefined` when the server needs none. */
  readonly token?: () => Promise<string | undefined>;
}

export function createHttpTerminalClient(options: HttpTerminalOptions = {}): TerminalClient {
  const createSocket =
    options.createSocket ?? ((url: string): TerminalSocket => new WebSocket(url) as TerminalSocket);
  const token = options.token ?? (() => mediaTokenFor(TERMINAL_PATH));
  const sockets = new Map<string, TerminalSocket>();
  let opened = 0;

  const send = (sessionId: string, data: TerminalRequest | Uint8Array): void => {
    const socket = sockets.get(sessionId);
    if (socket === undefined) return;
    socket.send(data instanceof Uint8Array ? new Uint8Array(data) : JSON.stringify(data));
  };

  return {
    hasAssistant: false,
    open: async (location, columns, rows, output, shellIntegration) => {
      const url = terminalSocketUrl(resolveBaseUrl(), globalThis.location.href, await token());
      const socket = createSocket(url);
      socket.binaryType = 'arraybuffer';
      opened += 1;
      const id = `http-terminal-${opened}`;
      return new Promise<string>((resolve, reject) => {
        let exited = false;
        const exit = (event: TerminalEvent = { type: 'exited' }) => {
          if (exited) return;
          exited = true;
          sockets.delete(id);
          output(event);
        };
        socket.onopen = () => {
          const request: TerminalRequest = {
            type: 'open',
            location,
            columns,
            rows,
            shellIntegration,
          };
          socket.send(JSON.stringify(request));
        };
        socket.onmessage = ({ data }) => {
          if (data instanceof ArrayBuffer) {
            output({ type: 'output', data: [...new Uint8Array(data)] });
            return;
          }
          const reply = JSON.parse(String(data)) as TerminalReply;
          if (reply.type === 'opened') {
            sockets.set(id, socket);
            resolve(id);
          } else if (reply.type === 'exited') {
            exit();
            socket.close();
          } else {
            reject(new Error(reply.message));
            socket.close();
          }
        };
        socket.onclose = () => {
          // Rejects only when the socket closed before `opened`.
          reject(new Error('The terminal connection closed.'));
          if (sockets.has(id)) exit();
        };
      });
    },
    close: async (sessionId) => {
      const socket = sockets.get(sessionId);
      if (socket === undefined) return false;
      send(sessionId, { type: 'close' });
      return true;
    },
    detach: (sessionId) => {
      const socket = sockets.get(sessionId);
      // Forgotten first, so that closing the socket is not reported as the shell exiting.
      sockets.delete(sessionId);
      socket?.close();
    },
    write: async (sessionId, data) => send(sessionId, data),
    resize: async (sessionId, columns, rows) => send(sessionId, { type: 'resize', columns, rows }),
    assist: () => Promise.reject(desktopHostRequiredError()),
    // Nothing was started for a conversation, so there is nothing to forget.
    assistClose: () => Promise.resolve(),
  };
}
