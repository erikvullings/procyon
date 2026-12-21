import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { FileManagerClient } from '../api/client/file-manager-client';
import type { ChatTabEntry } from '../features/chat/chat-tab-state';
import { t } from '../i18n';
import type {
  ChatReplyEvent,
  ChatReplyRequest,
  FileApproval,
  FileApprovalAnswer,
  WorkspaceProjection,
} from '../models';
import { createInitialAppState } from '../state';
import { createChatWiring } from './chat-wiring';
import { setUi } from './panels';
import type { ShellState } from './shell-state';
import { appStateWithWorkspace } from './test-app-state';

function fakeShell(client: Partial<FileManagerClient>): { shell: ShellState; entry: ChatTabEntry } {
  const entry: ChatTabEntry = {
    key: 'left:t1',
    paneId: 'left',
    tabId: 't1',
    workspaceId: 'w1',
    conversations: [
      { id: 'c1', title: '', updatedAt: '2026-11-12T10:00:00.000Z', messageCount: 0 },
    ],
    conversationId: 'c1',
    messages: [],
    attachments: [],
    images: [],
  };
  const shell = {
    client: client as FileManagerClient,
    chatByTab: new Map([[entry.key, entry]]),
    chatOpening: false,
    appState: createInitialAppState('mock'),
  } as unknown as ShellState;
  return { shell, entry };
}

beforeEach(() => {
  vi.stubGlobal('crypto', { randomUUID: () => 'req-1' });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('chat wiring', () => {
  it('sends the attached context exactly as previewed and saves the reply', async () => {
    const requests: ChatReplyRequest[] = [];
    const client = {
      streamChatReply: vi.fn(
        (request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          requests.push(request);
          onEvent({ type: 'delta', text: 'Two' });
          onEvent({ type: 'done', text: 'Two files.' });
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    entry.attachments = [
      {
        id: 'a1',
        kind: 'folder',
        label: 'Folder listing',
        text: 'Folder listing of /notes:\n- a.txt',
      },
    ];
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiring.send(client as unknown as FileManagerClient, entry.key, ' How many? ');

    expect(requests[0]).toEqual({
      requestId: 'req-1',
      workspaceId: 'w1',
      conversationId: 'c1',
      content: 'How many?',
      context: 'Folder listing of /notes:\n- a.txt',
      retry: false,
      // Reading public pages is on unless the setting turns it off (task 0363).
      allowWeb: true,
    });
    expect(entry.attachments).toEqual([]);
    expect(entry.messages.map((message) => message.role)).toEqual(['user', 'assistant']);
    expect(entry.pendingRequestId).toBeUndefined();
  });

  it('waits for the answer to a file change and shows what was changed', async () => {
    const decide = vi.fn(() => Promise.resolve(true));
    let entryRef: ChatTabEntry | undefined;
    let waiting: number | undefined;
    let wiringRef: ReturnType<typeof createChatWiring> | undefined;
    const client = {
      streamChatReply: vi.fn(
        (_request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          onEvent({
            type: 'approval',
            approval: {
              id: 'a1',
              kind: 'edit',
              path: 'notes.md',
              diff: '-old\n+new\n',
              added: 1,
              removed: 1,
              bytes: 4,
            },
          });
          waiting = entryRef?.approvals?.length;
          // The person answers while the reply is still running.
          wiringRef?.approve(
            client as unknown as FileManagerClient,
            'left:t1',
            'a1',
            'thisSession',
          );
          onEvent({
            type: 'fileChanged',
            path: 'notes.md',
            diff: '-old\n+new\n',
            added: 1,
            removed: 1,
            created: false,
          });
          onEvent({ type: 'done', text: 'Changed it.' });
          return Promise.resolve();
        },
      ),
      decideFileApproval: decide,
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    entryRef = entry;
    wiringRef = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiringRef.send(client as unknown as FileManagerClient, entry.key, 'Fix the note');

    expect(waiting).toBe(1);
    expect(decide).toHaveBeenCalledWith({ id: 'a1', owner: 'req-1', decision: 'thisSession' });
    expect(entry.approvals).toBeUndefined();
    expect(entry.changes?.map((change) => change.path)).toEqual(['notes.md']);
    expect(entry.messages.at(-1)?.content).toBe('Changed it.');
  });

  it('keeps the approval open when the person only asks not to see the rule again', async () => {
    const decide = vi.fn((_answer: FileApprovalAnswer) => Promise.resolve(true));
    let entryRef: ChatTabEntry | undefined;
    let afterAction: FileApproval[] | undefined;
    let wiringRef: ReturnType<typeof createChatWiring> | undefined;
    const client = {
      streamChatReply: vi.fn(
        (_request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          onEvent({
            type: 'approval',
            approval: {
              id: 'a1',
              kind: 'toolCall',
              path: 'exec',
              diff: '{}',
              added: 0,
              removed: 0,
              bytes: 2,
              proposal: { tool: 'exec', pattern: 'git status*' },
            },
          });
          wiringRef?.approve(
            client as unknown as FileManagerClient,
            'left:t1',
            'a1',
            'dontSuggest',
          );
          afterAction = entryRef?.approvals;
          wiringRef?.approve(
            client as unknown as FileManagerClient,
            'left:t1',
            'a1',
            'thisQuestion',
          );
          onEvent({ type: 'done', text: 'Ok.' });
          return Promise.resolve();
        },
      ),
      decideFileApproval: decide,
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    entryRef = entry;
    wiringRef = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiringRef.send(client as unknown as FileManagerClient, entry.key, 'Look');

    // The card stayed, without the offer, and the call was not decided by the action.
    expect(afterAction?.map((approval) => [approval.id, approval.proposal])).toEqual([
      ['a1', null],
    ]);
    expect(decide.mock.calls.map(([answer]) => answer.decision)).toEqual([
      'dontSuggest',
      'thisQuestion',
    ]);
    expect(entry.approvals).toBeUndefined();
  });

  it('keeps the choices of a question the model asked, until the next message', async () => {
    let entryRef: ChatTabEntry | undefined;
    const shown: (string[] | undefined)[] = [];
    const client = {
      streamChatReply: vi.fn(
        (request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          if (request.content === 'Tidy up') {
            onEvent({ type: 'question', options: ['Yes', 'No'] });
            onEvent({ type: 'done', text: 'Delete the drafts?\n\n1. Yes\n2. No' });
          } else {
            shown.push(entryRef?.questionOptions);
            onEvent({ type: 'done', text: 'Deleted.' });
          }
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    entryRef = entry;
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiring.send(client as unknown as FileManagerClient, entry.key, 'Tidy up');
    expect(entry.questionOptions).toEqual(['Yes', 'No']);

    await wiring.send(client as unknown as FileManagerClient, entry.key, 'Yes');
    expect(shown).toEqual([undefined]);
    expect(entry.questionOptions).toBeUndefined();
  });

  it('shows what a long tool call reports until the next event, and never saves it', async () => {
    const seen: (string | undefined)[] = [];
    let entryRef: ChatTabEntry | undefined;
    const client = {
      streamChatReply: vi.fn(
        (_request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          onEvent({ type: 'progress', text: 'Summarising a.pdf: part 1 of 3' });
          seen.push(entryRef?.progress);
          onEvent({ type: 'progress', text: 'Summarising a.pdf: part 2 of 3' });
          seen.push(entryRef?.progress);
          onEvent({ type: 'step', text: 'Summarised a.pdf (3 parts)' });
          seen.push(entryRef?.progress);
          onEvent({ type: 'done', text: 'Summary.' });
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    entryRef = entry;
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiring.send(client as unknown as FileManagerClient, entry.key, 'Summarise a.pdf');

    expect(seen).toEqual([
      'Summarising a.pdf: part 1 of 3',
      'Summarising a.pdf: part 2 of 3',
      undefined,
    ]);
    expect(entry.progress).toBeUndefined();
    expect(entry.messages[entry.messages.length - 1]).toMatchObject({
      role: 'assistant',
      steps: ['Summarised a.pdf (3 parts)'],
    });
  });

  it('sends the folder only when tools are on, shows the steps, and reviews a proposed note', async () => {
    const requests: ChatReplyRequest[] = [];
    const proposal = { draft: { title: 'T', content: 'C' } };
    const client = {
      streamChatReply: vi.fn(
        (request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          requests.push(request);
          onEvent({ type: 'step', text: 'Read a.txt' });
          onEvent({ type: 'noteProposal', proposal } as unknown as ChatReplyEvent);
          onEvent({ type: 'done', text: 'Drafted.' });
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    const showProposal = vi.fn(() => Promise.resolve());
    Object.assign(shell, {
      notesController: { showProposal },
      appState: appStateWithWorkspace({
        paneOrder: ['left', 'right'],
        panesById: { right: { activeTabId: 'r1' } },
      }),
      directories: new Map([['right:r1', { location: { uri: 'file:///project/' }, entries: [] }]]),
    });
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    // The other pane's folder is always the one the tools read, as in the terminal.
    await wiring.send(client as unknown as FileManagerClient, entry.key, 'On');

    expect(requests[0]?.toolsFolder).toBe('file:///project/');
    // The lookups move onto the reply, which shows them (and the backend saves them with it).
    expect(entry.steps).toEqual([]);
    expect(entry.messages[entry.messages.length - 1]).toMatchObject({
      role: 'assistant',
      steps: ['Read a.txt'],
    });
    expect(showProposal).toHaveBeenCalledWith(proposal);
  });

  it('reports a cloud endpoint without consent and never retries or prompts', async () => {
    const client = {
      streamChatReply: vi.fn(
        (_request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          onEvent({ type: 'failed', reason: 'consentRequired' });
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiring.send(client as unknown as FileManagerClient, entry.key, 'Hi');

    expect(client.streamChatReply).toHaveBeenCalledTimes(1);
    expect(entry.failure).toBe('consentRequired');
    expect(entry.error).toBe(t('chat', 'consentRequired'));
    expect(entry.pendingRequestId).toBeUndefined();
    // The person's message stays in the conversation; no reply was saved.
    expect(entry.messages.map((message) => message.role)).toEqual(['user']);
  });

  it('stops a reply in flight: the backend is told, and later events are ignored', async () => {
    let deliver: ((event: ChatReplyEvent) => void) | undefined;
    const client = {
      streamChatReply: vi.fn(
        (_request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          deliver = onEvent;
          return new Promise<void>(() => undefined);
        },
      ),
      cancelChatReply: vi.fn(() => Promise.resolve()),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    void wiring.send(client as unknown as FileManagerClient, entry.key, 'Long question');
    expect(entry.pendingRequestId).toBe('req-1');

    wiring.stop(client as unknown as FileManagerClient, entry.key);
    expect(client.cancelChatReply).toHaveBeenCalledWith('req-1');
    expect(entry.pendingRequestId).toBeUndefined();

    deliver?.({ type: 'done', text: 'too late' });
    expect(entry.messages.map((message) => message.role)).toEqual(['user']);
  });

  it('attaches the contents of one selected file, read only on request', async () => {
    const client = {
      loadEditableFile: vi.fn(() =>
        Promise.resolve({
          content: 'buy milk\n',
          revision: 'r1',
          size: 10,
          encoding: 'utf-8',
          lineEnding: 'lf' as const,
          byteOrderMark: false,
        }),
      ),
    };
    const { shell, entry } = fakeShell(client);
    setUi(shell, 'workspace', {
      paneOrder: ['left', 'right'],
      panesById: { left: { activeTabId: 't1' }, right: { activeTabId: 'f1' } },
    } as unknown as WorkspaceProjection);
    const folderKey = 'right:f1';
    shell.directories = new Map([
      [
        folderKey,
        {
          location: { providerId: 'local', uri: '/notes' },
          entries: [
            {
              id: 'e1',
              name: 'todo.md',
              kind: 'file',
              size: 10,
              location: { providerId: 'local', uri: '/notes/todo.md' },
            },
          ],
        },
      ],
    ]) as unknown as ShellState['directories'];
    shell.selections = new Map([
      [folderKey, { selectedEntryIds: ['e1'] }],
    ]) as unknown as ShellState['selections'];
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiring.attachFileContents(client as unknown as FileManagerClient, entry.key);

    expect(client.loadEditableFile).toHaveBeenCalledWith({
      location: { providerId: 'local', uri: '/notes/todo.md' },
    });
    expect(entry.attachments).toHaveLength(1);
    expect(entry.attachments[0]?.text).toBe('Contents of todo.md (10 B):\nbuy milk\n');
  });

  it('sends pasted images with the message and clears them once sent', async () => {
    const requests: ChatReplyRequest[] = [];
    const client = {
      streamChatReply: vi.fn(
        (request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          requests.push(request);
          onEvent({ type: 'done', text: 'A cat.' });
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    entry.images = [
      {
        id: 'i1',
        data: 'QUJD',
        mediaType: 'image/jpeg',
        previewUrl: 'data:image/jpeg;base64,QUJD',
      },
    ];
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiring.send(client as unknown as FileManagerClient, entry.key, 'What is this?');

    expect(requests[0]?.images).toEqual([{ data: 'QUJD', mediaType: 'image/jpeg' }]);
    expect(entry.images).toEqual([]);
  });

  it('checks vision before paste, blocks send during the check and refuses images without vision', async () => {
    const encoding = vi.fn();
    vi.stubGlobal('createImageBitmap', encoding);
    const client = {
      listLlmRoles: vi.fn(() =>
        Promise.resolve({ chat: { profileId: 'p1', model: 'm', allowCloud: false } }),
      ),
      listLlmProfiles: vi.fn(() =>
        Promise.resolve([{ id: 'p1', capabilities: ['chatCompletions'] }]),
      ),
    };
    const { shell, entry } = fakeShell(client as unknown as Partial<FileManagerClient>);
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    const fileManager = client as unknown as FileManagerClient;
    wiring.prepareImagePaste(fileManager);
    expect(client.listLlmRoles).toHaveBeenCalledTimes(1);
    const paste = wiring.pasteImages(fileManager, entry.key, [
      new Blob(['x'], { type: 'image/png' }),
    ]);
    await wiring.send(fileManager, entry.key, 'Look');
    await paste;

    expect(client.listLlmRoles).toHaveBeenCalledTimes(1);
    expect(encoding).not.toHaveBeenCalled();
    expect(entry.messages).toEqual([]);
    expect(entry.images).toEqual([]);
  });

  it('retries a failed reply without sending the message again', async () => {
    const requests: ChatReplyRequest[] = [];
    const client = {
      streamChatReply: vi.fn(
        (request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          requests.push(request);
          if (requests.length === 1) {
            onEvent({ type: 'delta', text: 'Partly' });
            onEvent({ type: 'failed', reason: 'unavailable' });
          } else {
            onEvent({ type: 'done', text: 'Whole.' });
          }
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
    };
    const { shell, entry } = fakeShell(client);
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });

    await wiring.send(client as unknown as FileManagerClient, entry.key, 'Question');
    expect(entry.partialReply).toBe('Partly');
    await wiring.retry(client as unknown as FileManagerClient, entry.key);

    expect(requests[1]).toMatchObject({ retry: true, content: '' });
    expect(entry.messages.map((message) => message.role)).toEqual(['user', 'assistant']);
    expect(entry.partialReply).toBeUndefined();
  });

  it('sends the chosen thinking effort and restores it when the conversation opens', async () => {
    const requests: ChatReplyRequest[] = [];
    const client = {
      streamChatReply: vi.fn(
        (request: ChatReplyRequest, onEvent: (event: ChatReplyEvent) => void) => {
          requests.push(request);
          onEvent({ type: 'done', text: 'Done.' });
          return Promise.resolve();
        },
      ),
      listChatConversations: vi.fn(() => Promise.resolve([])),
      getChatConversation: vi.fn(() =>
        Promise.resolve({
          id: 'c2',
          title: 'Deep',
          updatedAt: '2026-11-25T10:00:00.000Z',
          messages: [],
          thinking: 'high' as const,
        }),
      ),
    };
    const { shell, entry } = fakeShell(client);
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });
    wiring.setThinking(entry.key, 'low');
    await wiring.send(client as unknown as FileManagerClient, entry.key, 'Quick one');
    expect(requests[0]?.thinking).toBe('low');

    wiring.select(client as unknown as FileManagerClient, entry.key, 'c2');
    await vi.waitFor(() => expect(entry.conversationId).toBe('c2'));
    await vi.waitFor(() => expect(entry.thinking).toBe('high'));
  });

  it('attaches nothing when the other pane shows no folder', () => {
    const { shell, entry } = fakeShell({});
    const wiring = createChatWiring(shell, { replaceWorkspace: vi.fn() });
    expect(wiring.folderAvailable(entry.key)).toBe(false);
    expect(wiring.attachFolder(entry.key)).toBeUndefined();
    expect(entry.attachments).toEqual([]);
  });
});
