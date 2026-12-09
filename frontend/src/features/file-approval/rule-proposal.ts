import m from 'mithril';
import { t } from '../../i18n';
import type { FileApproval, FileApprovalDecision, RuleProposal } from '../../models';

/** The rule as the person reads it: its pattern, or the tool alone. */
export function proposalLabel(proposal: RuleProposal): string {
  return proposal.pattern ?? proposal.tool;
}

/**
 * The two extra answers beside approve and decline: accept the rule, or never see it again. They
 * show whatever rule the backend offers. The backend decides alone (task 0429): it never offers
 * a rule for a command that deletes, writes outside the working folder, runs as another user or
 * that it cannot read, and it ignores an answer that names one.
 */
export function proposalButtons(
  approval: FileApproval,
  answer: (decision: FileApprovalDecision) => void,
): m.Children[] {
  const proposal = approval.proposal ?? undefined;
  if (proposal === undefined) return [];
  const label = proposalLabel(proposal);
  return [
    m(
      'button.btn-flat.fm-approval-button.fm-approval-always',
      { type: 'button', onclick: () => answer('alwaysAllow') },
      t('fileApproval', 'alwaysAllow', { rule: label }),
    ),
    m(
      'button.btn-flat.fm-approval-button.fm-approval-suppress',
      { type: 'button', onclick: () => answer('dontSuggest') },
      t('fileApproval', 'dontSuggest'),
    ),
  ];
}
