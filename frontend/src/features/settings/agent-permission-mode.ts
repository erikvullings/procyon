import { t } from '../../i18n';
import { AGENT_PERMISSION_MODES, type AgentPermissionMode } from '../../models/settings';

/** The label of a permission mode (task 0391). */
export function permissionModeLabel(mode: AgentPermissionMode): string {
  switch (mode) {
    case 'plan':
      return t('agentPermissions', 'modePlan');
    case 'ask':
      return t('agentPermissions', 'modeAsk');
    case 'acceptEdits':
      return t('agentPermissions', 'modeAcceptEdits');
    case 'auto':
      return t('agentPermissions', 'modeAuto');
  }
}

/** Whether `value` names a permission mode. */
export function isPermissionMode(value: string): value is AgentPermissionMode {
  return (AGENT_PERMISSION_MODES as readonly string[]).includes(value);
}

/**
 * The mode a `/mode` argument names: `plan`, `ask`, `edits` (or `accept-edits`, `acceptEdits`) or
 * `auto`; `null` for `default`, which goes back to the settings' default; `undefined` when it
 * names none.
 */
export function parsePermissionMode(text: string): AgentPermissionMode | null | undefined {
  const word = text
    .trim()
    .toLowerCase()
    .replace(/[\s_-]/gu, '');
  switch (word) {
    case 'plan':
    case 'ask':
    case 'auto':
      return word;
    case 'edits':
    case 'acceptedits':
      return 'acceptEdits';
    case 'default':
      return null;
    default:
      return undefined;
  }
}
