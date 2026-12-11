import { describe, expect, it } from 'vitest';
import type { AgentPermissionRule } from '../../models/settings';
import { parsePermissionsArgument, permissionsOutput, ruleLines } from './permissions-command';

const rules: AgentPermissionRule[] = [
  { tool: 'edit_file', pattern: '*.env', permission: 'deny' },
  { tool: 'exec', pattern: 'git status*', permission: 'allow', learned: true },
];

describe('/permissions', () => {
  it('parses list and remove', () => {
    expect(parsePermissionsArgument('')).toEqual({ kind: 'list' });
    expect(parsePermissionsArgument('remove 2')).toEqual({ kind: 'remove', number: 2 });
    expect(parsePermissionsArgument('what')).toEqual({ kind: 'invalid' });
  });

  it('marks learned rules in the list', () => {
    const lines = ruleLines(rules);
    expect(lines[0]).toBe('1. deny edit_file *.env');
    expect(lines[1]).toMatch(/^2\. allow exec git status\* \(.+\)$/);
  });

  it('removes only learned rules', async () => {
    const removed: AgentPermissionRule[] = [];
    const permissions = {
      list: async () => rules,
      remove: async (rule: AgentPermissionRule) => void removed.push(rule),
    };
    expect((await permissionsOutput(permissions, 'remove 1')).notice).toBe(true);
    expect((await permissionsOutput(permissions, 'remove 9')).notice).toBe(true);
    expect((await permissionsOutput(permissions, 'remove 2')).notice).toBe(false);
    expect(removed).toEqual([rules[1]]);
  });
});
