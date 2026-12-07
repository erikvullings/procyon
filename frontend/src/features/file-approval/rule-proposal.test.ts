import { describe, expect, it } from 'vitest';
import type { FileApproval } from '../../models';
import { fileApprovalCard } from './file-approval-card';
import { commandMayBecomeRule, offeredProposal, proposalLabel } from './rule-proposal';

const site = { cwd: '/work/app', home: '/home/me' };

function approval(command: string, pattern = 'git status*'): FileApproval {
  return {
    id: 'a1',
    kind: 'toolCall',
    path: 'exec',
    diff: JSON.stringify({ command }),
    added: 0,
    removed: 0,
    bytes: 1,
    proposal: { tool: 'exec', pattern, subject: command },
  };
}

describe('rule proposals', () => {
  it('offers a rule for a harmless command and labels it by its pattern', () => {
    const offered = offeredProposal(approval('git status --short'), site);
    expect(offered && proposalLabel(offered)).toBe('git status*');
  });

  it('offers no rule for a command that deletes or writes outside the workspace', () => {
    expect(commandMayBecomeRule('git status', site)).toBe(true);
    expect(commandMayBecomeRule('find . -name x -delete', site)).toBe(false);
    expect(commandMayBecomeRule('cp a.txt /etc/a.txt', site)).toBe(false);
    expect(commandMayBecomeRule('cp a.txt ../b.txt', site)).toBe(false);
    expect(commandMayBecomeRule('cp a.txt out/b.txt', site)).toBe(true);
    expect(commandMayBecomeRule('cp a.txt /work/app/out/b.txt', site)).toBe(true);
    expect(commandMayBecomeRule('curl -o f https://x.test', site)).toBe(false);
    expect(offeredProposal(approval('git clean -fd'), site)).toBeUndefined();
  });

  it('offers a rule for files and other tools without a command check', () => {
    const file: FileApproval = {
      ...approval('x'),
      kind: 'edit',
      proposal: { tool: 'edit_file', pattern: 'src/*', subject: 'src/a.ts' },
    };
    expect(offeredProposal(file)).toBeDefined();
    expect(offeredProposal({ ...file, proposal: null })).toBeUndefined();
  });

  it('shows the third and fourth choices on the card and sends their decisions', () => {
    const answers: string[] = [];
    const card = fileApprovalCard(approval('git status'), (decision) => answers.push(decision));
    const text = JSON.stringify(card);
    expect(text).toContain('Approve and always allow git status*');
    const buttons = collect(card);
    for (const button of buttons) button();
    expect(answers).toEqual(expect.arrayContaining(['alwaysAllow', 'dontSuggest']));
  });
});

/** The click handlers of the proposal buttons in a card's vnode tree. */
function collect(node: unknown): (() => void)[] {
  const found: (() => void)[] = [];
  const visit = (value: unknown): void => {
    if (Array.isArray(value)) value.forEach(visit);
    else if (value !== null && typeof value === 'object') {
      const vnode = value as {
        tag?: unknown;
        attrs?: { onclick?: () => void };
        children?: unknown;
      };
      if (
        /fm-approval-(always|suppress)/.test(
          String((vnode.attrs as { className?: string } | undefined)?.className),
        ) &&
        vnode.attrs?.onclick
      ) {
        found.push(vnode.attrs.onclick);
      }
      visit(vnode.children);
    }
  };
  visit(node);
  return found;
}
