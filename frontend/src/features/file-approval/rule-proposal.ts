import m from 'mithril';
import { t } from '../../i18n';
import type { FileApproval, FileApprovalDecision, RuleProposal } from '../../models';
import { effectsOf } from '../terminal/command-effects';
import type { CommandSite } from '../terminal/dangerous-command';

/** The rule as the person reads it: its pattern, or the tool alone. */
export function proposalLabel(proposal: RuleProposal): string {
  return proposal.pattern ?? proposal.tool;
}

/** Whether a path a command writes stays inside the working folder. */
function insideWorkspace(path: string, site: CommandSite): boolean {
  if (path.startsWith('(') || path.startsWith('~') || path.startsWith('$')) return false;
  if (path.split(/[\\/]/).includes('..')) return false;
  const absolute = path.startsWith('/') || path.startsWith('\\') || /^[A-Za-z]:/.test(path);
  if (!absolute) return true;
  const cwd = site.cwd?.replace(/[\\/]+$/, '');
  return (
    cwd !== undefined && cwd !== '' && path.startsWith(cwd) && /^[\\/]/.test(path.slice(cwd.length))
  );
}

/**
 * Whether a command may be offered as a standing rule: only when Procyon's own effects summary
 * (task 0364) can read it and it deletes nothing, writes nowhere outside the working folder and
 * runs no script that does (task 0409). The backend leaves this to the front end, which owns the
 * only command parser.
 */
export function commandMayBecomeRule(command: string, site: CommandSite): boolean {
  const effects = effectsOf(command, site);
  return (
    effects.readable &&
    !effects.privilege &&
    effects.deletes.length === 0 &&
    effects.writes.every((path) => insideWorkspace(path, site)) &&
    effects.scripts.every((script) => script.known && !script.deletes && !script.outsideFolder)
  );
}

/** The proposal worth showing: absent when the effects check vetoes it. */
export function offeredProposal(
  approval: FileApproval,
  site: CommandSite = {},
): RuleProposal | undefined {
  const proposal = approval.proposal ?? undefined;
  if (proposal === undefined) return undefined;
  if (proposal.tool === 'exec') {
    if (proposal.subject == null || !commandMayBecomeRule(proposal.subject, site)) {
      return undefined;
    }
  }
  return proposal;
}

/** The two extra answers beside approve and decline: accept the rule, or never see it again. */
export function proposalButtons(
  approval: FileApproval,
  answer: (decision: FileApprovalDecision) => void,
  site: CommandSite = {},
): m.Children[] {
  const proposal = offeredProposal(approval, site);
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
