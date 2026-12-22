import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { SshPromptRequest } from '../../models/connection';
import { SshPromptDialog } from './ssh-prompt-dialog';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const request: SshPromptRequest = {
  promptId: 'p1',
  connectionId: 'c1',
  name: 'Second factor',
  instructions: 'Enter the code',
  prompts: [
    { text: 'Password: ', echo: false },
    { text: 'Verification code: ', echo: true },
  ],
};

describe('SshPromptDialog', () => {
  it('hides secret answers, shows the server text and sends the answers in order', () => {
    const onAnswer = vi.fn();
    m.mount(root, {
      view: () =>
        m(SshPromptDialog, { request, connectionName: 'Work server', onAnswer, onCancel: vi.fn() }),
    });
    m.redraw.sync();

    expect(root.textContent).toContain('Work server');
    expect(root.textContent).toContain('Second factor');
    expect(root.textContent).toContain('Enter the code');
    const inputs = [...root.querySelectorAll('input')];
    expect(inputs.map((input) => input.type)).toEqual(['password', 'text']);

    for (const [input, value] of [
      [inputs[0], 'secret'],
      [inputs[1], '123456'],
    ] as const) {
      if (input === undefined) throw new Error('missing input');
      input.value = value;
      input.dispatchEvent(new Event('input', { bubbles: true }));
    }
    [...root.querySelectorAll('button')].find((b) => b.textContent === 'Continue')?.click();

    expect(onAnswer).toHaveBeenCalledWith(['secret', '123456']);
  });

  it('cancels without answers', () => {
    const onCancel = vi.fn();
    m.mount(root, {
      view: () => m(SshPromptDialog, { request, onAnswer: vi.fn(), onCancel }),
    });
    m.redraw.sync();
    [...root.querySelectorAll('button')].find((b) => b.textContent === 'Cancel')?.click();
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it('shows nothing while no round is waiting', () => {
    m.mount(root, {
      view: () => m(SshPromptDialog, { request: undefined, onAnswer: vi.fn(), onCancel: vi.fn() }),
    });
    m.redraw.sync();
    expect(root.querySelectorAll('input')).toHaveLength(0);
  });
});
