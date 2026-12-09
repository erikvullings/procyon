import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { FileApprovalAnswer } from '../../models';

// Task 0409: the approval answer (including the rule decisions) and the proposal on the approval
// event travel the same way over both adapters. Both carry the generated DTO unchanged, so the
// HTTP request function and the Tauri command receive exactly the same object.
const tauriInvoke = vi.hoisted(() => vi.fn());
const requestDecision = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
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
