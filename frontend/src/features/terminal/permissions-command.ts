import { t } from '../../i18n';
import type { AgentPermissionRule } from '../../models/settings';

/** What `/permissions` needs from the owner: the saved rules and a way to delete one. */
export interface TerminalPermissions {
  readonly list: () => Promise<readonly AgentPermissionRule[]>;
  readonly remove: (rule: AgentPermissionRule) => Promise<void>;
}

/** What `/permissions <argument>` asks for. */
export type PermissionsInput =
  | { readonly kind: 'list' }
  | { readonly kind: 'remove'; readonly number: number }
  | { readonly kind: 'invalid' };

export function parsePermissionsArgument(argument: string): PermissionsInput {
  const text = argument.trim();
  if (text === '') return { kind: 'list' };
  const match = /^(?:remove|rm|delete)\s+(\d+)$/i.exec(text);
  return match === null ? { kind: 'invalid' } : { kind: 'remove', number: Number(match[1]) };
}

/** One numbered line per rule; rules accepted from an approval prompt are marked learned. */
export function ruleLines(rules: readonly AgentPermissionRule[]): string[] {
  return rules.map((rule, at) => {
    const learned = rule.learned === true ? ` (${t('agentPermissions', 'learned')})` : '';
    return `${at + 1}. ${rule.permission} ${rule.tool}${rule.pattern ? ` ${rule.pattern}` : ''}${learned}`;
  });
}

/** The text of `/permissions`, and whether it is a notice rather than information. */
export async function permissionsOutput(
  permissions: TerminalPermissions | undefined,
  argument: string,
): Promise<{ readonly lines: string[]; readonly notice: boolean }> {
  if (permissions === undefined) {
    return { lines: [t('terminal', 'slashUnsupported')], notice: true };
  }
  const input = parsePermissionsArgument(argument);
  if (input.kind === 'invalid') {
    return { lines: [t('agentPermissions', 'permissionsUsage')], notice: true };
  }
  const rules = await permissions.list();
  if (input.kind === 'remove') {
    const rule = rules[input.number - 1];
    if (rule === undefined) {
      return { lines: [t('agentPermissions', 'permissionsNoRule')], notice: true };
    }
    if (rule.learned !== true) {
      return { lines: [t('agentPermissions', 'permissionsOnlyLearned')], notice: true };
    }
    await permissions.remove(rule);
    return {
      lines: [t('agentPermissions', 'permissionsRemoved', { number: input.number })],
      notice: false,
    };
  }
  return {
    lines:
      rules.length === 0
        ? [t('agentPermissions', 'permissionsNone')]
        : [...ruleLines(rules), t('agentPermissions', 'permissionsHint')],
    notice: false,
  };
}
