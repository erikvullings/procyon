import type m from 'mithril';
import { describe, expect, it } from 'vitest';
import type { FileApproval } from '../../models';
import { approvalQuestion, fileApprovalCard } from './file-approval-card';

const deletion: FileApproval = {
  id: 'd1',
  kind: 'delete',
  path: 'notes/old.md',
  diff: '--- notes/old.md\n+++ notes/old.md\n@@ -1,2 +0,0 @@\n-one\n-two\n',
  added: 0,
  removed: 2,
  bytes: 0,
};

/** The text of a rendered vnode tree. */
function textOf(children: m.Children): string {
  if (children == null || typeof children === 'boolean') return '';
  if (typeof children === 'string' || typeof children === 'number') return String(children);
  if (Array.isArray(children)) return children.map(textOf).join('');
  const vnode = children as m.Vnode;
  return textOf(vnode.children as m.Children) || (vnode.text == null ? '' : String(vnode.text));
}

/** Every button label of a card. */
function buttonLabels(children: m.Children): string[] {
  if (children == null || typeof children !== 'object') return [];
  if (Array.isArray(children)) return children.flatMap(buttonLabels);
  const vnode = children as m.Vnode;
  const own =
    typeof vnode.tag === 'string' && vnode.tag.startsWith('button')
      ? [textOf(vnode.children as m.Children)]
      : [];
  return [...own, ...buttonLabels(vnode.children as m.Children)];
}

describe('the approval card of a deletion', () => {
  it('asks to delete the file and shows how many lines go', () => {
    const question = textOf(approvalQuestion(deletion));
    expect(question).toContain('notes/old.md');
    expect(question.toLowerCase()).toContain('delete');
    expect(question).toContain('−2');
  });

  it('offers no "this session" answer: a deletion is asked every time', () => {
    const answers: string[] = [];
    const card = fileApprovalCard(deletion, (decision) => answers.push(decision));
    const labels = buttonLabels(card);
    expect(labels).toHaveLength(2);
    expect(labels).not.toContain('This session');
  });

  it('keeps the three answers for an edit', () => {
    const edit: FileApproval = { ...deletion, kind: 'edit', added: 1, removed: 1 };
    expect(buttonLabels(fileApprovalCard(edit, () => undefined))).toHaveLength(3);
  });
});
