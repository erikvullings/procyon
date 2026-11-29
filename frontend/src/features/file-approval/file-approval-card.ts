import m from 'mithril';
import { t } from '../../i18n';
import type { FileApproval, FileApprovalDecision } from '../../models';

/** A unified diff with added and removed lines marked, for the person to review (task 0371). */
export function diffView(diff: string): m.Children {
  return m(
    'pre.fm-terminal-assist-diff',
    { 'aria-label': t('terminal', 'assistEditDiff') },
    diff.split('\n').map((line) => {
      const kind =
        line.startsWith('+++') || line.startsWith('---')
          ? '.fm-terminal-diff-file'
          : line.startsWith('+')
            ? '.fm-terminal-diff-added'
            : line.startsWith('-')
              ? '.fm-terminal-diff-removed'
              : line.startsWith('@@')
                ? '.fm-terminal-diff-hunk'
                : '';
      return m(`span${kind}`, `${line}\n`);
    }),
  );
}

/** What the person is asked: the file and, for a change, how many lines it adds and removes. */
export function approvalQuestion(approval: FileApproval): m.Children {
  return approval.kind === 'edit'
    ? [
        t('terminal', 'assistEditAsk', { path: approval.path }),
        ' ',
        m('span.fm-terminal-diff-added', `+${approval.added}`),
        ' ',
        m('span.fm-terminal-diff-removed', `−${approval.removed}`),
      ]
    : [t('terminal', 'assistWriteAsk', { folder: './' }), ' ', m('code', approval.path)];
}

/**
 * The card the chat and the terminal show for a change that waits for the person: the question,
 * the diff, and the same three answers in both (this question, this session, decline).
 */
export function fileApprovalCard(
  approval: FileApproval,
  answer: (decision: FileApprovalDecision) => void,
): m.Children {
  const button = (label: string, decision: FileApprovalDecision, primary = false): m.Children =>
    m(
      `button.btn-flat.fm-approval-button${primary ? '.fm-approval-primary' : ''}`,
      { type: 'button', onclick: () => answer(decision) },
      label,
    );
  return m('.fm-approval', { role: 'group', 'aria-label': approval.path }, [
    m('.fm-approval-row', [
      m('span.fm-approval-question', approvalQuestion(approval)),
      m('.fm-approval-buttons', [
        button(t('terminal', 'assistWriteAllow'), 'question', true),
        button(t('terminal', 'assistWriteSession'), 'session'),
        button(t('terminal', 'assistDecline'), 'decline'),
      ]),
    ]),
    diffView(approval.diff),
  ]);
}
