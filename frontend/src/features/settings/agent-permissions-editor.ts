import m, { type FactoryComponent } from 'mithril';
import { FlatButton, Switch, TextInput } from 'mithril-materialized';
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
  const learned = next.learned === true ? { learned: true } : {};
  return pattern
    ? { tool: next.tool, pattern: next.pattern, permission: next.permission, ...learned }
    : { tool: next.tool, permission: next.permission, ...learned };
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
      rule.learned === true
        ? m(
            'span.fm-permission-learned',
            { title: t('agentPermissions', 'learnedHint') },
            t('agentPermissions', 'learned'),
          )
        : undefined,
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
        m(Switch, {
          className: 'fm-agent-sandboxed-auto',
          label: t('agentPermissions', 'sandboxedAuto'),
          checked: attrs.permissions.sandboxedAuto,
          left: t('agentPermissions', 'off'),
          right: t('agentPermissions', 'on'),
          onchange: (checked: boolean) =>
            attrs.onChange({ ...attrs.permissions, sandboxedAuto: checked }),
        }),
        m('p.helper-text', t('agentPermissions', 'sandboxedAutoHint')),
        m(Switch, {
          className: 'fm-agent-run-code',
          label: t('agentPermissions', 'runCode'),
          checked: attrs.permissions.runCode,
          left: t('agentPermissions', 'off'),
          right: t('agentPermissions', 'on'),
          onchange: (checked: boolean) =>
            attrs.onChange({ ...attrs.permissions, runCode: checked }),
        }),
        m('p.helper-text', t('agentPermissions', 'runCodeHint')),
        m(TextInput, {
          className: 'fm-agent-web-search-url',
          label: t('agentPermissions', 'webSearchUrl'),
          helperText: t('agentPermissions', 'webSearchUrlHint'),
          value: attrs.permissions.webSearchUrl,
          oninput: (webSearchUrl: string) => attrs.onChange({ ...attrs.permissions, webSearchUrl }),
        }),
        m('label.fm-mcp-field.fm-permission-threshold', [
          m('span', t('agentPermissions', 'suggestAfter')),
          m('input[type=number]', {
            min: 0,
            max: 50,
            value: attrs.permissions.ruleSuggestionThreshold,
            oninput: (event: InputEvent) => {
              const value = Number.parseInt((event.currentTarget as HTMLInputElement).value, 10);
              attrs.onChange({
                ...attrs.permissions,
                ruleSuggestionThreshold: Number.isFinite(value) ? Math.max(0, value) : 0,
              });
            },
          }),
        ]),
        m('p.helper-text', t('agentPermissions', 'suggestAfterHint')),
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
