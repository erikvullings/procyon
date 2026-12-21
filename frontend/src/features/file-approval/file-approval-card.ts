import m from 'mithril';
import { t } from '../../i18n';
import type { FileApproval, FileApprovalDecision } from '../../models';
import { dangerText, effectsList, sandboxText } from './command-assessment';
import { proposalButtons } from './rule-proposal';

/** A unified diff with added and removed lines marked, for the person to review (task 0371). */
export function diffView(diff: string): m.Children {
  return m(
    'pre.fm-approval-diff',
    { 'aria-label': t('fileApproval', 'diff') },
    diff.split('\n').map((line) => {
      const kind =
        line.startsWith('+++') || line.startsWith('---')
          ? '.fm-diff-file'
          : line.startsWith('+')
            ? '.fm-diff-added'
            : line.startsWith('-')
              ? '.fm-diff-removed'
              : line.startsWith('@@')
                ? '.fm-diff-hunk'
                : '';
      return m(`span${kind}`, `${line}\n`);
    }),
  );
}

/** The arguments of a tool call, as the model wrote them (task 0370). */
function argumentsView(text: string): m.Children {
  return m('pre.fm-approval-diff', { 'aria-label': t('fileApproval', 'arguments') }, text);
}

/**
 * What the card shows below the question: a diff for a file; for a tool call its arguments, and
 * for a command line what the backend found it does (task 0429) and why it needs a person's yes
 * even where commands may run on their own.
 */
export function approvalBody(approval: FileApproval): m.Children {
  if (approval.kind !== 'toolCall') return diffView(approval.diff);
  const command = approval.command ?? undefined;
  const sandbox = sandboxText(command?.sandboxed);
  return [
    command === undefined ? undefined : effectsList(command, '.fm-approval-effects'),
    sandbox === undefined ? undefined : m('p.fm-approval-sandbox', sandbox),
    command?.danger == null
      ? undefined
      : m(
          'p.fm-approval-danger',
          t('terminal', 'autoApproveAsks', { reason: dangerText(command.danger) }),
        ),
    argumentsView(approval.diff),
  ];
}

/** What the person is asked: the file and, for a change, how many lines it adds and removes. */
export function approvalQuestion(approval: FileApproval): m.Children {
  if (approval.kind === 'toolCall') {
    return t('fileApproval', 'toolCallAsk', { tool: approval.path });
  }
  if (approval.kind === 'delete') {
    return [
      t('fileApproval', 'deleteAsk', { path: approval.path }),
      ' ',
      m('span.fm-diff-removed', `−${approval.removed}`),
    ];
  }
  return approval.kind === 'edit'
    ? [
        t('fileApproval', 'editAsk', { path: approval.path }),
        ' ',
        m('span.fm-diff-added', `+${approval.added}`),
        ' ',
        m('span.fm-diff-removed', `−${approval.removed}`),
      ]
    : t('fileApproval', 'createAsk', { path: approval.path });
}

/**
 * The card the chat and the terminal show for a change that waits for the person: the question,
 * the diff, and the same three answers in both (this question, this session, decline); a deletion has no
 * "this session".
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
        button(t('fileApproval', 'allow'), 'thisQuestion', true),
        // A deletion is asked every time: there is no standing answer for it.
        approval.kind === 'delete'
          ? undefined
          : button(t('fileApproval', 'thisSession'), 'thisSession'),
        ...proposalButtons(approval, answer),
        button(t('fileApproval', 'decline'), 'decline'),
      ]),
    ]),
    approvalBody(approval),
  ]);
}
