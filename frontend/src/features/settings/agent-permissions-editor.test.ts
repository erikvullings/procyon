import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { agentPermissionsFromDto } from '../../api/client/settings-mapping';
import type { AgentPermissionSettings } from '../../models/settings';
import { DEFAULT_AGENT_PERMISSIONS } from '../../models/settings';
import { AgentPermissionsEditor } from './agent-permissions-editor';

let root: HTMLDivElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

/** Renders the editor the way the settings dialog does; returns what it last reported. */
function render(initial: AgentPermissionSettings): { current: () => AgentPermissionSettings } {
  let shown = initial;
  m.mount(root, {
    view: () =>
      m(AgentPermissionsEditor, {
        permissions: shown,
        onChange: (next) => {
          shown = next;
        },
      }),
  });
  m.redraw.sync();
  return { current: () => shown };
}

function buttonLabelled(text: string): HTMLButtonElement {
  const button = [...root.querySelectorAll('button')].find((candidate) =>
    candidate.textContent?.includes(text),
  );
  if (button === undefined) throw new Error(`no ${text} button`);
  return button;
}

function input(element: HTMLInputElement | HTMLSelectElement, value: string, kind: string): void {
  element.value = value;
  element.dispatchEvent(new Event(kind));
  m.redraw.sync();
}

describe('AgentPermissionsEditor', () => {
  it('changes the default mode', () => {
    const editor = render(DEFAULT_AGENT_PERMISSIONS);
    const select = root.querySelector('select') as HTMLSelectElement;
    input(select, 'acceptEdits', 'change');
    expect(editor.current().defaultMode).toBe('acceptEdits');
  });

  it('turns command execution on', () => {
    const editor = render(DEFAULT_AGENT_PERMISSIONS);
    const toggle = root.querySelector(
      '.fm-agent-commands input[type=checkbox]',
    ) as HTMLInputElement;
    toggle.click();
    m.redraw.sync();
    expect(editor.current().allowCommands).toBe(true);
  });

  it('turns the sandbox shortcut and run_code on, and keeps the search address', () => {
    const editor = render(DEFAULT_AGENT_PERMISSIONS);
    for (const name of ['sandboxed-auto', 'run-code']) {
      (root.querySelector(`.fm-agent-${name} input[type=checkbox]`) as HTMLInputElement).click();
      m.redraw.sync();
    }
    expect(editor.current().sandboxedAuto).toBe(true);
    expect(editor.current().runCode).toBe(true);
    const input = root.querySelector('.fm-agent-web-search-url input') as HTMLInputElement;
    input.value = 'http://localhost:8080';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    m.redraw.sync();
    expect(editor.current().webSearchUrl).toBe('http://localhost:8080');
    expect(
      agentPermissionsFromDto({
        defaultMode: 'ask',
        rules: [],
        sandboxedAuto: true,
        runCode: true,
        webSearchUrl: 'http://x',
      }),
    ).toMatchObject({ sandboxedAuto: true, runCode: true, webSearchUrl: 'http://x' });
  });

  it('adds, edits and removes a rule', () => {
    const editor = render(DEFAULT_AGENT_PERMISSIONS);
    buttonLabelled('Add rule').click();
    m.redraw.sync();
    expect(editor.current().rules).toEqual([{ tool: '', permission: 'ask' }]);
    const [tool, pattern] = [...root.querySelectorAll('.fm-permission-rule input')] as [
      HTMLInputElement,
      HTMLInputElement,
    ];
    input(tool, 'edit_file', 'input');
    input(pattern, '*.env', 'input');
    const decision = root.querySelectorAll('select')[1] as HTMLSelectElement;
    input(decision, 'deny', 'change');
    expect(editor.current().rules).toEqual([
      { tool: 'edit_file', pattern: '*.env', permission: 'deny' },
    ]);
    // An emptied pattern covers every call of the tool again.
    input(pattern, '  ', 'input');
    expect(editor.current().rules).toEqual([{ tool: 'edit_file', permission: 'deny' }]);
    buttonLabelled('Remove').click();
    m.redraw.sync();
    expect(editor.current().rules).toEqual([]);
  });
});

describe('agentPermissionsFromDto', () => {
  it('falls back to asking for missing or unknown values', () => {
    expect(agentPermissionsFromDto(undefined)).toEqual(DEFAULT_AGENT_PERMISSIONS);
    expect(
      agentPermissionsFromDto({
        defaultMode: 'auto',
        rules: [{ tool: 'web_fetch', pattern: null, permission: 'deny' }],
      }),
    ).toEqual({
      defaultMode: 'auto',
      rules: [{ tool: 'web_fetch', permission: 'deny' }],
      allowCommands: false,
      sandboxedAuto: false,
      runCode: false,
      webSearchUrl: '',
      ruleSuggestionThreshold: 3,
    });
  });

  it('keeps the learned mark and the threshold both ways', () => {
    const dto = {
      defaultMode: 'ask' as const,
      rules: [
        { tool: 'exec', pattern: 'git status*', permission: 'allow' as const, learned: true },
      ],
      allowCommands: true,
      sandboxedAuto: false,
      runCode: false,
      webSearchUrl: '',
      ruleSuggestionThreshold: 5,
    };
    const permissions = agentPermissionsFromDto(dto);
    expect(permissions.rules[0]?.learned).toBe(true);
    expect(permissions.ruleSuggestionThreshold).toBe(5);
  });
});
