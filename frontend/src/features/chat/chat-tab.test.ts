import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatConversationSummary } from '../../models';
import { ChatTab, type ChatTabAttrs } from './chat-tab';
import type { ChatTabEntry } from './chat-tab-state';

// The header row is the pane's breadcrumb bar (task 0324), so its buttons are part of its contract.
const conversations: ChatConversationSummary[] = [
  { id: 'c1', title: 'Naming a folder', updatedAt: '2026-11-15T09:00:00.000Z', messageCount: 4 },
];

const entry = (): ChatTabEntry => ({
  key: 'k',
  paneId: 'p' as never,
  tabId: 't' as never,
  workspaceId: 'w',
  conversations,
  conversationId: 'c1',
  messages: [],
  attachments: [],
  images: [],
});

const noop = () => undefined;

describe('ChatTab header', () => {
  let root: HTMLElement;

  beforeEach(() => {
    root = document.createElement('div');
    document.body.appendChild(root);
  });

  afterEach(() => {
    m.render(root, null);
    root.remove();
  });

  function render(overrides: Partial<ChatTabAttrs> = {}): void {
    m.render(
      root,
      m(ChatTab, {
        entry: entry(),
        folderAvailable: false,
        folderSelection: { selected: 0, selectedFiles: 0 },
        onNew: noop,
        onSelect: noop,
        onRename: noop,
        onDelete: noop,
        onFork: noop,
        onRewind: noop,
        onSend: noop,
        onStop: noop,
        onRetry: noop,
        onApprove: noop,
        onToggleAutoApprove: noop,
        onThinking: noop,
        defaultPermissionMode: 'ask',
        onPermissionMode: noop,
        onAttachFolder: () => undefined,
        onAttachSelection: () => undefined,
        onAttachFileContents: noop,
        onDetach: noop,
        images: [],
        onPrepareImagePaste: noop,
        onPasteImages: noop,
        onRemoveImage: noop,
        ...overrides,
      }),
    );
    m.redraw();
  }

  function headerLabels(): string[] {
    return [...root.querySelectorAll('.fm-chat-header .fm-chat-chrome-icon')].map(
      (node) => node.getAttribute('aria-label') ?? '',
    );
  }

  it('reads Chat › <title> and opens the earlier conversations from the title', () => {
    render();
    const title = root.querySelector('.fm-chat-header .fm-chat-toggle') as HTMLButtonElement;
    expect(root.querySelector('.fm-chat-header .fm-chat-title')?.textContent).toBe('Chat');
    expect(title.textContent).toBe('Naming a folder');
    expect(root.querySelector('.fm-chat-list')).toBeNull();
    title.click();
    render();
    expect(root.querySelector('.fm-chat-list')?.textContent).toContain('Naming a folder');
  });

  it('shows the placeholder while a chat has no title yet', () => {
    render({
      entry: {
        ...entry(),
        conversations: [
          { id: 'c1', title: '', updatedAt: '2026-11-15T09:00:00.000Z', messageCount: 4 },
        ],
      },
    });
    expect(root.querySelector('.fm-chat-header .fm-chat-current')?.textContent).toBe(
      'Untitled chat',
    );
  });

  it('names the mode in use on a button and lists every mode with what it allows', () => {
    const onPermissionMode = vi.fn();
    render({ folderAvailable: true, onPermissionMode });
    const button = () =>
      root.querySelector('.fm-chat-status .fm-chat-mode-button') as HTMLButtonElement;
    // No "settings default" wording: the settings' default mode is simply shown.
    expect(button().textContent).toBe('Ask before changes');
    expect(root.querySelector('.fm-chat-mode-menu')).toBeNull();
    button().click();
    render({ folderAvailable: true, onPermissionMode });
    const items = [...root.querySelectorAll<HTMLButtonElement>('.fm-chat-mode-item')];
    expect(items.map((item) => item.querySelector('.fm-chat-mode-name')?.textContent)).toEqual([
      'Plan (read-only)',
      'Ask before changes',
      'Accept file edits',
      'Auto',
    ]);
    expect(items[1]?.getAttribute('aria-checked')).toBe('true');
    expect(items[1]?.querySelector('.fm-chat-mode-hint')?.textContent).not.toBe('');
    items[3]?.click();
    expect(onPermissionMode).toHaveBeenLastCalledWith('auto');
    // Choosing the settings' default again goes back to following it.
    render({ folderAvailable: true, onPermissionMode });
    button().click();
    render({ folderAvailable: true, onPermissionMode });
    (root.querySelectorAll('.fm-chat-mode-item')[1] as HTMLButtonElement).click();
    expect(onPermissionMode).toHaveBeenLastCalledWith(undefined);
  });

  it('stays where the person scrolled to, and follows again from the bottom', () => {
    render();
    const box = root.querySelector('.fm-chat-messages') as HTMLElement;
    // jsdom has no layout: give the box a height and a settable scroll position.
    let top = 0;
    Object.defineProperties(box, {
      scrollHeight: { value: 1000, configurable: true },
      clientHeight: { value: 100, configurable: true },
      scrollTop: { get: () => top, set: (value: number) => (top = value), configurable: true },
    });
    // Reading back to the top: later redraws (hover, a toggled section) must not pull it down.
    top = 0;
    box.dispatchEvent(new Event('scroll'));
    render();
    render();
    expect(top).toBe(0);
    // Back at the bottom: the end stays in view as the reply grows.
    top = 900;
    box.dispatchEvent(new Event('scroll'));
    top = 850;
    render();
    expect(top).toBe(1000);
  });

  it('moves and extends the selection to the current chat line edges', () => {
    render();
    const input = root.querySelector('textarea') as HTMLTextAreaElement;
    input.value = 'first\nsecond\nthird';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.setSelectionRange(9, 9);
    const press = (key: string, shiftKey = false) =>
      input.dispatchEvent(new KeyboardEvent('keydown', { key, shiftKey, cancelable: true }));
    expect(press('Home', true)).toBe(false);
    expect([input.selectionStart, input.selectionEnd, input.selectionDirection]).toEqual([
      6,
      9,
      'backward',
    ]);
    expect(press('End', true)).toBe(false);
    expect([input.selectionStart, input.selectionEnd]).toEqual([9, 12]);
    expect(press('Home')).toBe(false);
    expect([input.selectionStart, input.selectionEnd]).toEqual([6, 6]);
    expect(input.value).toBe('first\nsecond\nthird');
  });

  it('steps back through earlier messages with ArrowUp and forward again with ArrowDown', () => {
    const withHistory: Partial<ChatTabAttrs> = {
      entry: {
        ...entry(),
        messages: [
          { role: 'user', content: 'first question' },
          { role: 'assistant', content: 'answer' },
          { role: 'user', content: 'second question' },
        ],
      },
    };
    render(withHistory);
    const input = root.querySelector('textarea') as HTMLTextAreaElement;
    input.value = 'half typed';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.setSelectionRange(0, 0);
    const press = (key: string) => {
      input.dispatchEvent(new KeyboardEvent('keydown', { key, cancelable: true }));
      render(withHistory);
      return (root.querySelector('textarea') as HTMLTextAreaElement).value;
    };
    expect(press('ArrowUp')).toBe('second question');
    expect(press('ArrowUp')).toBe('first question');
    expect(press('ArrowUp')).toBe('first question');
    expect(press('ArrowDown')).toBe('second question');
    expect(press('ArrowDown')).toBe('half typed');
  });

  it('hands a message written during a reply to the wiring, which queues it', () => {
    const onSend = vi.fn();
    render({ entry: { ...entry(), pendingRequestId: 'r1' }, onSend });
    const input = root.querySelector('textarea') as HTMLTextAreaElement;
    expect(input.disabled).toBe(false);
    input.value = 'an answer for later';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', cancelable: true }));
    expect(onSend).toHaveBeenCalledExactlyOnceWith('an answer for later', undefined);
  });

  it('shows the queued hint and takes the message back with Esc', () => {
    const onTakeBackQueued = vi.fn();
    render({
      entry: { ...entry(), pendingRequestId: 'r1', queued: { content: 'later' } },
      onTakeBackQueued,
    });
    expect(root.querySelector('.fm-chat-queued-hint')?.textContent).toContain('Esc');
    const input = root.querySelector('textarea') as HTMLTextAreaElement;
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }));
    expect(onTakeBackQueued).toHaveBeenCalledOnce();
  });

  it('folds the tool calls of a reply into a collapsed summary that counts repeats', () => {
    render({
      entry: {
        ...entry(),
        messages: [
          { role: 'user', content: 'check it' },
          {
            role: 'assistant',
            content: 'done',
            steps: ['Read a.json', 'Read a.json', 'Read a.json', 'Search b'],
          },
        ],
      },
    });
    const steps = root.querySelector('details.fm-chat-steps') as HTMLDetailsElement;
    expect(steps.open).toBe(false);
    expect(steps.querySelector('summary')?.textContent).toBe('Ran 4 tool calls');
    expect([...steps.querySelectorAll('li')].map((item) => item.textContent)).toEqual([
      'Read a.json ×3',
      'Search b',
    ]);
  });

  it('routes image items to attachment handling and keeps native text paste available', () => {
    const onPrepareImagePaste = vi.fn();
    const onPasteImages = vi.fn();
    render({ onPrepareImagePaste, onPasteImages });
    const input = root.querySelector('textarea') as HTMLTextAreaElement;
    input.focus();
    expect(onPrepareImagePaste).toHaveBeenCalledTimes(1);

    const image = new File(['image'], 'clipboard.png', { type: 'image/png' });
    const textItem = { kind: 'string', type: 'text/plain', getAsFile: () => null };
    const imageItem = { kind: 'file', type: 'image/png', getAsFile: () => image };
    for (const items of [[textItem], [textItem, imageItem]]) {
      const event = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(event, 'clipboardData', {
        value: { items, getData: () => 'Short clipboard text' },
      });
      expect(input.dispatchEvent(event)).toBe(true);
    }
    expect(onPasteImages).toHaveBeenCalledExactlyOnceWith([image]);
  });

  it('offers a new chat, the AI settings and a new tab, in that order', () => {
    render({ onNewTab: noop, onOpenSettings: noop });
    expect(headerLabels()).toEqual(['New chat', 'Open AI settings', 'New tab']);
  });

  it('drops the favourites heart, which has no meaning beside a chat', () => {
    render({ onNewTab: noop, onOpenSettings: noop });
    expect(root.querySelector('[aria-label="Favourites"]')).toBeNull();
  });

  it('opens the AI settings from the header', () => {
    const onOpenSettings = vi.fn();
    render({ onOpenSettings });
    (root.querySelector('.fm-chat-header [aria-label="Open AI settings"]') as HTMLElement).click();
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it('shows a change that waits for approval and sends the answer', () => {
    const answers: string[] = [];
    render({
      entry: {
        ...entry(),
        pendingRequestId: 'r1',
        approvals: [
          {
            id: 'a1',
            kind: 'edit',
            path: 'notes.md',
            diff: '--- notes.md\n+++ notes.md\n-old\n+new\n',
            added: 1,
            removed: 1,
            bytes: 4,
          },
        ],
      },
      onApprove: (id, decision) => answers.push(`${id}:${decision}`),
    });
    expect(root.querySelector('.fm-approval')?.textContent).toContain('notes.md');
    expect(root.querySelector('.fm-diff-added')).not.toBeNull();
    const buttons = [...root.querySelectorAll<HTMLButtonElement>('.fm-approval-button')];
    expect(buttons).toHaveLength(3);
    buttons[0]?.click();
    buttons[2]?.click();
    expect(answers).toEqual(['a1:thisQuestion', 'a1:decline']);
  });

  it('offers auto-approve only while a folder is open, and toggles it', () => {
    const toggles: string[] = [];
    const switchOf = () =>
      [...root.querySelectorAll<HTMLButtonElement>('button')].find((button) =>
        button.getAttribute('aria-label')?.startsWith('Auto-approve'),
      );
    render({ onToggleAutoApprove: () => toggles.push('auto') });
    expect(switchOf()).toBeUndefined();
    render({
      folderAvailable: true,
      entry: { ...entry(), autoApprove: true },
      onToggleAutoApprove: () => toggles.push('auto'),
    });
    expect(switchOf()?.getAttribute('aria-pressed')).toBe('true');
    switchOf()?.click();
    expect(toggles).toEqual(['auto']);
  });

  it('shows a tool from a server as its arguments, not a diff', () => {
    render({
      entry: {
        ...entry(),
        pendingRequestId: 'r1',
        approvals: [
          {
            id: 't1',
            kind: 'toolCall',
            path: 'srv.peek',
            diff: '{\n  "q": "-5"\n}',
            added: 0,
            removed: 0,
            bytes: 14,
          },
        ],
      },
    });
    const card = root.querySelector('.fm-approval');
    expect(card?.textContent).toContain('Run srv.peek?');
    expect(card?.textContent).toContain('"q": "-5"');
    // Nothing in a tool's arguments is coloured as an added or removed line.
    expect(card?.querySelector('.fm-diff-removed, .fm-diff-added')).toBeNull();
    expect(card?.querySelectorAll('.fm-approval-button')).toHaveLength(3);
  });

  it('offers no settings button where Settings cannot be opened', () => {
    render({ onNewTab: noop });
    expect(root.querySelector('.fm-chat-header [aria-label="Open AI settings"]')).toBeNull();
  });
});

describe('ChatTab fork from here', () => {
  let root: HTMLElement;

  beforeEach(() => {
    root = document.createElement('div');
    document.body.appendChild(root);
  });

  afterEach(() => {
    m.render(root, null);
    root.remove();
  });

  function render(onFork: (keep: number) => void, onRewind: (keep: number) => void = noop): void {
    m.render(
      root,
      m(ChatTab, {
        entry: {
          ...entry(),
          messages: [
            { role: 'user', content: 'Which files are large?' },
            { role: 'assistant', content: 'The ISO.' },
          ],
        },
        folderAvailable: false,
        folderSelection: { selected: 0, selectedFiles: 0 },
        onNew: noop,
        onSelect: noop,
        onRename: noop,
        onDelete: noop,
        onFork,
        onRewind,
        onSend: noop,
        onStop: noop,
        onRetry: noop,
        onApprove: noop,
        onToggleAutoApprove: noop,
        onThinking: noop,
        defaultPermissionMode: 'ask',
        onPermissionMode: noop,
        onAttachFolder: () => undefined,
        onAttachSelection: () => undefined,
        onAttachFileContents: noop,
        onDetach: noop,
        images: [],
        onPrepareImagePaste: noop,
        onPasteImages: noop,
        onRemoveImage: noop,
      }),
    );
  }

  it('steps the thinking effort from the status bar, back to the default after the last', () => {
    const onThinking = vi.fn();
    const draw = (thinking?: 'high') =>
      m.render(
        root,
        m(ChatTab, {
          entry: { ...entry(), ...(thinking === undefined ? {} : { thinking }) },
          folderAvailable: false,
          folderSelection: { selected: 0, selectedFiles: 0 },
          onNew: noop,
          onSelect: noop,
          onRename: noop,
          onDelete: noop,
          onFork: noop,
          onRewind: noop,
          onSend: noop,
          onStop: noop,
          onRetry: noop,
          onApprove: noop,
          onToggleAutoApprove: noop,
          onThinking,
          defaultPermissionMode: 'ask',
          onPermissionMode: () => undefined,
          onAttachFolder: () => undefined,
          onAttachSelection: () => undefined,
          onAttachFileContents: noop,
          onDetach: noop,
          images: [],
          onPrepareImagePaste: noop,
          onPasteImages: noop,
          onRemoveImage: noop,
        }),
      );
    const toggle = () =>
      root.querySelector('.fm-chat-status .fm-chat-thinking-toggle') as HTMLButtonElement;
    // No label in the chat: the status bar's button names the effort in its tooltip only.
    expect(root.querySelector('select[aria-label="Thinking effort for this chat"]')).toBeNull();
    draw();
    expect(toggle().getAttribute('aria-label')).toBe('Thinking: default');
    toggle().click();
    expect(onThinking).toHaveBeenLastCalledWith('off');
    draw('high');
    toggle().click();
    expect(onThinking).toHaveBeenLastCalledWith(undefined);
  });

  it('forks before a question and puts it in the draft, or up to and with a reply', () => {
    const onFork = vi.fn();
    render(onFork);
    const question = root.querySelector(
      '[aria-label="Edit: new chat from before this question"]',
    ) as HTMLButtonElement;
    question.click();
    expect(onFork).toHaveBeenLastCalledWith(0);
    render(onFork);
    expect((root.querySelector('textarea') as HTMLTextAreaElement).value).toBe(
      'Which files are large?',
    );
    (
      root.querySelector('[aria-label="Fork: new chat up to this reply"]') as HTMLButtonElement
    ).click();
    expect(onFork).toHaveBeenLastCalledWith(2);
  });

  it('rewinds only on the second click; a question goes back to the draft and a reply stays', () => {
    const onRewind = vi.fn();
    render(noop, onRewind);
    // Fork, rewind, edit and copy are the question's actions, in that order.
    const rewind = (): HTMLButtonElement =>
      root.querySelectorAll('.fm-chat-message-actions button')[1] as HTMLButtonElement;
    rewind().click();
    expect(onRewind).not.toHaveBeenCalled();
    render(noop, onRewind);
    expect(rewind().getAttribute('aria-label')).toBe(
      'Rewind: click again to delete this and later messages',
    );
    rewind().click();
    expect(onRewind).toHaveBeenLastCalledWith(0);
    render(noop, onRewind);
    expect((root.querySelector('textarea') as HTMLTextAreaElement).value).toBe(
      'Which files are large?',
    );
  });
});

describe('ChatTab "Remember this"', () => {
  let root: HTMLElement;

  beforeEach(() => {
    root = document.createElement('div');
    document.body.appendChild(root);
  });

  afterEach(() => {
    m.render(root, null);
    root.remove();
  });

  function render(overrides: Partial<ChatTabAttrs>): void {
    m.render(
      root,
      m(ChatTab, {
        entry: {
          ...entry(),
          messages: [
            { role: 'user', content: 'Rename it' },
            { role: 'assistant', content: 'SECRET ANSWER TEXT' },
          ],
        },
        folderAvailable: false,
        folderSelection: { selected: 0, selectedFiles: 0 },
        onNew: noop,
        onSelect: noop,
        onRename: noop,
        onDelete: noop,
        onFork: noop,
        onRewind: noop,
        onSend: noop,
        onStop: noop,
        onRetry: noop,
        onApprove: noop,
        onToggleAutoApprove: noop,
        onThinking: noop,
        defaultPermissionMode: 'ask',
        onPermissionMode: noop,
        onAttachFolder: () => undefined,
        onAttachSelection: () => undefined,
        onAttachFileContents: noop,
        onDetach: noop,
        images: [],
        onPrepareImagePaste: noop,
        onPasteImages: noop,
        onRemoveImage: noop,
        ...overrides,
      }),
    );
    m.redraw.sync();
  }

  const remember = (): HTMLButtonElement | null =>
    root.querySelector('.fm-chat-message-assistant [aria-label="Remember this"]');

  it('is disabled with an explanation while learning is off', () => {
    render({ lessonsEnabled: false, onRemember: () => Promise.resolve() });
    const button = root.querySelector(
      '.fm-chat-message-assistant [aria-label="Turn on learning lessons in Settings to use this"]',
    ) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
  });

  it("is only on replies, and opens a form that sends the person's words, not the answer", async () => {
    const onRemember = vi.fn(() => Promise.resolve());
    render({ lessonsEnabled: true, onRemember });
    expect(root.querySelectorAll('[aria-label="Remember this"]').length).toBe(1);
    expect(remember()?.getAttribute('aria-label')).toBe('Remember this');
    remember()?.click();
    render({ lessonsEnabled: true, onRemember });
    const words = root.querySelector('.fm-chat-remember textarea') as HTMLTextAreaElement;
    words.value = 'name folders in lower case';
    words.dispatchEvent(new Event('input'));
    render({ lessonsEnabled: true, onRemember });
    (root.querySelector('.fm-chat-remember') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(onRemember).toHaveBeenCalledWith('name folders in lower case', undefined);
    expect(JSON.stringify(onRemember.mock.calls)).not.toContain('SECRET ANSWER TEXT');
  });

  it('has no action when the host cannot remember', () => {
    render({ lessonsEnabled: true });
    expect(root.querySelector('[aria-label="Remember this"]')).toBeNull();
  });
});
