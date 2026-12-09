import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatReplyEvent, ChatReplyRequest, FileApprovalAnswer } from '../../models';

type Channel = { onmessage: (message: unknown) => void };

// Task 0409: the approval answer (including the rule decisions) and the proposal on the approval
// event travel the same way over both adapters. Both carry the generated DTO unchanged, so the
// HTTP request function and the Tauri command receive exactly the same object.
const tauriInvoke = vi.hoisted(() => vi.fn());
const requestDecision = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {
    onmessage: (message: unknown) => void;
    constructor(onmessage: (message: unknown) => void = () => undefined) {
      this.onmessage = onmessage;
    }
  },
  convertFileSrc: (path: string) => path,
  invoke: (...args: unknown[]) => tauriInvoke(...args),
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({}) }));
vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({}) }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '0.0.0' }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => undefined }));
vi.mock('@tauri-apps/plugin-process', () => ({ relaunch: async () => undefined }));
vi.mock('../generated/file-manager-api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../generated/file-manager-api')>()),
  decideFileApproval: (...args: unknown[]) => requestDecision(...args),
}));

import { HttpFileManagerClient } from './http-file-manager-client';
import { TauriFileManagerClient } from './tauri-file-manager-client';

const answers: FileApprovalAnswer[] = (['alwaysAllow', 'dontSuggest', 'thisQuestion'] as const).map(
  (decision) => ({ id: 'a1', owner: 'request-1', decision }),
);

// Task 0429: the backend's reading of a command (effects, danger, read-only verdict) rides on the
// approval event. Both adapters pass the generated DTO through untouched.
const assessed: ChatReplyEvent = {
  type: 'approval',
  approval: {
    id: 'a1',
    kind: 'toolCall',
    path: 'exec',
    diff: '{"command":"rm -rf build"}',
    added: 0,
    removed: 0,
    bytes: 25,
    command: {
      readOnly: false,
      danger: 'workingFolder',
      effects: {
        readable: true,
        programs: ['rm'],
        writes: [],
        deletes: ['build'],
        network: false,
        privilege: false,
        scripts: [],
      },
    },
  },
};

describe('the command assessment on an approval over the HTTP and Tauri adapters (task 0429)', () => {
  const request = { requestId: 'r1', workspaceId: 'w1', content: 'go' } as ChatReplyRequest;

  it('arrives unchanged through the Tauri channel', async () => {
    tauriInvoke.mockImplementation(async (_command: string, args: { events: Channel }) => {
      args.events.onmessage(assessed);
    });
    const seen: ChatReplyEvent[] = [];
    await new TauriFileManagerClient().streamChatReply(request, (event) => seen.push(event));
    expect(seen).toEqual([assessed]);
  });

  it('arrives unchanged through the HTTP stream', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(`${JSON.stringify(assessed)}\n`, { status: 200 })),
    );
    const seen: ChatReplyEvent[] = [];
    await new HttpFileManagerClient().streamChatReply(request, (event) => seen.push(event));
    vi.unstubAllGlobals();
    expect(seen).toEqual([assessed]);
  });
});

describe('file approval answers over the HTTP and Tauri adapters (task 0409)', () => {
  beforeEach(() => {
    tauriInvoke.mockReset();
    requestDecision.mockReset();
  });

  it.each(answers)('sends the $decision answer unchanged through both', async (answer) => {
    requestDecision.mockResolvedValue({ status: 204, headers: new Headers() });
    tauriInvoke.mockResolvedValue(true);

    expect(await new HttpFileManagerClient().decideFileApproval(answer)).toBe(true);
    expect(await new TauriFileManagerClient().decideFileApproval(answer)).toBe(true);

    expect(requestDecision).toHaveBeenCalledWith(answer);
    expect(tauriInvoke).toHaveBeenCalledWith('decide_file_approval', { answer });
  });

  it('reports an answer nothing waits for as false through both', async () => {
    requestDecision.mockResolvedValue({ status: 404, headers: new Headers() });
    tauriInvoke.mockResolvedValue(false);
    const answer = answers[0] as FileApprovalAnswer;

    expect(await new HttpFileManagerClient().decideFileApproval(answer)).toBe(false);
    expect(await new TauriFileManagerClient().decideFileApproval(answer)).toBe(false);
  });
});
