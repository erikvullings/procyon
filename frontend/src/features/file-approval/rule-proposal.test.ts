import { describe, expect, it } from 'vitest';
import type { CommandAssessment, FileApproval } from '../../models';
import { fileApprovalCard } from './file-approval-card';
import { proposalButtons, proposalLabel } from './rule-proposal';

function approval(command: string, pattern = 'git status*'): FileApproval {
  return {
    id: 'a1',
    kind: 'toolCall',
    path: 'exec',
    diff: JSON.stringify({ command }),
    added: 0,
    removed: 0,
    bytes: 1,
    proposal: { tool: 'exec', pattern },
  };
}

const quiet: CommandAssessment = {
  readOnly: false,
  effects: {
    readable: true,
    programs: ['git'],
    writes: [],
    deletes: [],
    network: false,
    privilege: false,
    scripts: [],
  },
};

describe('rule proposals', () => {
  it('shows the rule the backend offers and labels it by its pattern', () => {
    const offered = approval('git status --short').proposal;
    expect(offered && proposalLabel(offered)).toBe('git status*');
    expect(proposalLabel({ tool: 'github__create_issue' })).toBe('github__create_issue');
  });

  it('shows exactly what the backend offers: no rule means no buttons, a rule means two', () => {
    const answers: string[] = [];
    const answer = (decision: string) => answers.push(decision);
    expect(proposalButtons({ ...approval('git clean -fd'), proposal: null }, answer)).toEqual([]);
    expect(proposalButtons(approval('git status'), answer)).toHaveLength(2);
    // Nothing is decided here by looking at the command: the backend offers no rule for one that
    // deletes or writes outside the workspace, and the front end shows whatever it receives.
    expect(proposalButtons(approval('find . -delete', 'find*'), answer)).toHaveLength(2);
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

  it('shows what the backend found the command does, and why it needs a yes', () => {
    const risky: FileApproval = {
      ...approval('git status'),
      proposal: null,
      command: {
        ...quiet,
        danger: 'workingFolder',
        effects: { ...quiet.effects, programs: ['rm'], deletes: ['build'] },
      },
    };
    const text = JSON.stringify(fileApprovalCard(risky, () => undefined));
    expect(text).toContain('Deletes: build');
    expect(text).toContain('Asks because it');
    const plain = JSON.stringify(fileApprovalCard(approval('git status'), () => undefined));
    expect(plain).not.toContain('fm-approval-effects');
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
