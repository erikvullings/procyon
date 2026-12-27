import type { CommandAssessment } from '../../models';
import type { TerminalClient, TerminalEvent } from './terminal-client';

const NOTHING: CommandAssessment['effects'] = {
  readable: true,
  programs: [],
  writes: [],
  deletes: [],
  network: false,
  privilege: false,
  scripts: [],
};

/**
 * What the mock backend "found" for the commands it can be asked to run, from a fixture: the mock
 * reads no command line (task 0429). Any other command asks, with nothing known about it.
 */
const ASSESSMENTS: Readonly<Record<string, CommandAssessment>> = {
  'ls -la': { readOnly: true, effects: { ...NOTHING, programs: ['ls'] } },
  'rm -rf build': {
    readOnly: false,
    effects: { ...NOTHING, programs: ['rm'], deletes: ['build'] },
  },
  'rm -rf ~': {
    readOnly: false,
    danger: 'home',
    effects: { ...NOTHING, programs: ['rm'], deletes: ['~'] },
  },
};
const UNKNOWN: CommandAssessment = { readOnly: false, effects: NOTHING };

/**
 * An in-memory {@link TerminalClient}: sessions echo what is written to them and the assistant
 * answers with a fixed text (or, for `run: <command>`, asks to run it with a fixture verdict). Tests inspect `sessions` and `assistRequests`; nothing runs.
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

  detach(_sessionId: string): void {
    // A mock session has no connection to drop.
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
    // `run: <command>` asks to run a command, with the backend's verdict from the fixtures.
    const command = /^run: (.+)$/.exec(request.request ?? '')?.[1];
    if (command !== undefined) {
      return {
        text: '',
        runCommand: command,
        runDetails: {
          explanation: 'Mock command.',
          assessment: ASSESSMENTS[command] ?? UNKNOWN,
        },
      };
    }
    return { text: 'Mock assistant reply.' };
  }

  async assistClose(_sessionId: string): Promise<void> {
    // Nothing is kept per session.
  }
}
