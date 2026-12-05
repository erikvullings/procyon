import m, { type FactoryComponent } from 'mithril';
import { FlatButton, Switch } from 'mithril-materialized';
import { t } from '../../i18n';
import {
  AGENT_PERMISSION_MODES,
  type AgentPermission,
  type AgentPermissionMode,
  type AgentPermissionRule,
  type AgentPermissionSettings,
} from '../../models/settings';
import { permissionModeLabel } from './agent-permission-mode';

export interface AgentPermissionsEditorAttrs {
  readonly permissions: AgentPermissionSettings;
  readonly onChange: (permissions: AgentPermissionSettings) => void;
}

const PERMISSIONS: readonly AgentPermission[] = ['allow', 'ask', 'deny'];

function permissionLabel(permission: AgentPermission): string {
  switch (permission) {
    case 'allow':
      return t('agentPermissions', 'allow');
    case 'ask':
      return t('agentPermissions', 'ask');
    case 'deny':
      return t('agentPermissions', 'deny');
  }
}

/** A rule with a changed field; an empty pattern covers every call of the tool. */
function changed(
  rule: AgentPermissionRule,
  patch: Partial<AgentPermissionRule>,
): AgentPermissionRule {
  const next = { ...rule, ...patch };
  const pattern = next.pattern?.trim();
  return pattern
    ? { tool: next.tool, pattern: next.pattern, permission: next.permission }
    : { tool: next.tool, permission: next.permission };
}

/**
 * The assistants' default permission mode and the person's allow/ask/deny rules (task 0391). The
 * backend decides with them before every tool call; rules without a tool are dropped on save.
 */
export const AgentPermissionsEditor: FactoryComponent<AgentPermissionsEditorAttrs> = () => {
  const setRules = (attrs: AgentPermissionsEditorAttrs, rules: AgentPermissionRule[]): void =>
    attrs.onChange({ ...attrs.permissions, rules });

  const ruleRow = (
    attrs: AgentPermissionsEditorAttrs,
    rule: AgentPermissionRule,
    index: number,
  ): m.Children => {
    const update = (patch: Partial<AgentPermissionRule>): void => {
      const rules = [...attrs.permissions.rules];
      rules[index] = changed(rule, patch);
      setRules(attrs, rules);
    };
    return m('.fm-permission-rule', { key: index }, [
      m('label.fm-mcp-field', [
        m('span', t('agentPermissions', 'tool')),
        m('input[type=text]', {
          value: rule.tool,
          placeholder: 'edit_file',
          autocomplete: 'off',
          spellcheck: false,
          oninput: (event: InputEvent) =>
            update({ tool: (event.currentTarget as HTMLInputElement).value }),
        }),
      ]),
      m('label.fm-mcp-field', [
        m('span', t('agentPermissions', 'pattern')),
        m('input[type=text]', {
          value: rule.pattern ?? '',
          placeholder: '*.env',
          autocomplete: 'off',
          spellcheck: false,
          oninput: (event: InputEvent) =>
            update({ pattern: (event.currentTarget as HTMLInputElement).value }),
        }),
      ]),
      m('label.fm-mcp-field', [
        m('span', t('agentPermissions', 'decision')),
        m(
          'select.browser-default',
          {
            value: rule.permission,
            onchange: (event: Event) =>
              update({
                permission: (event.currentTarget as HTMLSelectElement).value as AgentPermission,
              }),
          },
          PERMISSIONS.map((permission) =>
            m('option', { value: permission }, permissionLabel(permission)),
          ),
        ),
      ]),
      m(FlatButton, {
        label: t('agentPermissions', 'remove'),
        onclick: () =>
          setRules(
            attrs,
            attrs.permissions.rules.filter((_, at) => at !== index),
          ),
      }),
    ]);
  };

  return {
    view: ({ attrs }) =>
      m('.fm-agent-permissions', [
        m('h6', t('agentPermissions', 'title')),
        m('p.helper-text', t('agentPermissions', 'hint')),
        m('label.fm-mcp-field', [
          m('span', t('agentPermissions', 'defaultMode')),
          m(
            'select.browser-default',
            {
              value: attrs.permissions.defaultMode,
              onchange: (event: Event) =>
                attrs.onChange({
                  ...attrs.permissions,
                  defaultMode: (event.currentTarget as HTMLSelectElement)
                    .value as AgentPermissionMode,
                }),
            },
            AGENT_PERMISSION_MODES.map((mode) =>
              m('option', { value: mode }, permissionModeLabel(mode)),
            ),
          ),
        ]),
        m('p.helper-text', t('agentPermissions', 'modesHint')),
        m(Switch, {
          className: 'fm-agent-commands',
          label: t('agentPermissions', 'allowCommands'),
          checked: attrs.permissions.allowCommands,
          left: t('agentPermissions', 'off'),
          right: t('agentPermissions', 'on'),
          onchange: (checked: boolean) =>
            attrs.onChange({ ...attrs.permissions, allowCommands: checked }),
        }),
        m('p.helper-text', t('agentPermissions', 'allowCommandsHint')),
        attrs.permissions.rules.length === 0
          ? m('p.fm-mcp-empty', t('agentPermissions', 'empty'))
          : attrs.permissions.rules.map((rule, index) => ruleRow(attrs, rule, index)),
        m(FlatButton, {
          label: t('agentPermissions', 'add'),
          onclick: () =>
            setRules(attrs, [...attrs.permissions.rules, { tool: '', permission: 'ask' }]),
        }),
        m('p.helper-text', t('agentPermissions', 'rulesHint')),
      ]),
  };
};
