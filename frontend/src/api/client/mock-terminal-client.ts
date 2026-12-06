import type { TerminalClient, TerminalEvent } from './terminal-client';

/**
 * An in-memory {@link TerminalClient}: sessions echo what is written to them and the assistant
 * answers with a fixed text. Tests inspect `sessions` and `assistRequests`; nothing runs.
 */
export class MockTerminalClient implements TerminalClient {
  readonly sessions = new Map<
    string,
    { readonly output: (event: TerminalEvent) => void; readonly written: Uint8Array[] }
  >();
  readonly assistRequests: Parameters<TerminalClient['assist']>[0][] = [];
  private nextSession = 1;

  async open(
    _location: Parameters<TerminalClient['open']>[0],
    _columns: number,
    _rows: number,
    output: (event: TerminalEvent) => void,
    _shellIntegration: boolean,
  ): Promise<string> {
    const id = `mock-terminal-${this.nextSession++}`;
    this.sessions.set(id, { output, written: [] });
    return id;
  }

  async close(sessionId: string): Promise<boolean> {
    const session = this.sessions.get(sessionId);
    session?.output({ type: 'exited' });
    return this.sessions.delete(sessionId);
  }

  async write(sessionId: string, data: Uint8Array): Promise<void> {
    const session = this.sessions.get(sessionId);
    if (session === undefined) return;
    session.written.push(data);
    session.output({ type: 'output', data: [...data] });
  }

  async resize(_sessionId: string, _columns: number, _rows: number): Promise<void> {
    // The mock has no terminal grid.
  }

  async assist(
    request: Parameters<TerminalClient['assist']>[0],
  ): ReturnType<TerminalClient['assist']> {
    this.assistRequests.push(request);
    return { text: 'Mock assistant reply.' };
  }

  async assistClose(_sessionId: string): Promise<void> {
    // Nothing is kept per session.
  }
}
