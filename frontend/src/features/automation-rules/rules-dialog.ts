import m, { type FactoryComponent } from 'mithril';
import type { RecipeClient } from '../../api/client/recipe-client';
import type { RuleClient } from '../../api/client/rule-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type {
  AutomationRule,
  Location,
  OperationTriggerKind,
  Recipe,
  RuleActivity,
  RuleCondition,
  RuleDryRun,
  RuleSchedule,
  RuleTrigger,
} from '../../models';
import {
  CONDITION_TYPES,
  conditionText,
  exportRules,
  movesToTrash,
  newCondition,
  newRule,
  newTrigger,
  ruleProblem,
  TRIGGER_TYPES,
  unattendedRecipes,
  updateCondition,
} from './rule-form';

export interface RulesRequest {
  /** The active pane's folder, which a new rule watches. */
  readonly folder: Location;
}

export interface RulesDialogAttrs {
  readonly request: RulesRequest | undefined;
  readonly client: RuleClient & Pick<RecipeClient, 'listRecipes'>;
  readonly onCopy: (text: string) => void;
  readonly onClose: () => void;
}

/** "Automation rules" (task 0533): recipes that run by themselves. */
export const RulesDialog: FactoryComponent<RulesDialogAttrs> = () => {
  let rules: AutomationRule[] = [];
  let recipes: Recipe[] = [];
  let activity: RuleActivity[] = [];
  let editing: AutomationRule | undefined;
  /** The text of each condition as typed, so "1." stays "1.". */
  let typed: Record<string, string> = {};
  let dryRun: RuleDryRun | undefined;
  let importText: string | undefined;
  let failure: string | undefined;
  let shown: RulesRequest | undefined;

  async function attempt(work: () => Promise<void>): Promise<void> {
    failure = undefined;
    try {
      await work();
    } catch (error) {
      failure = errorText(error);
    }
    m.redraw();
  }

  const reload = (client: RulesDialogAttrs['client']): Promise<void> =>
    attempt(async () => {
      [rules, recipes, activity] = await Promise.all([
        client.listRules(),
        client.listRecipes(),
        client.ruleActivity(),
      ]);
    });

  function edit(rule: AutomationRule | undefined): void {
    editing = rule;
    typed = {};
    dryRun = undefined;
    failure = undefined;
  }

  function select<T extends string>(
    label: string,
    value: T,
    options: readonly (readonly [T, string])[],
    onChange: (value: T) => void,
  ): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m(
        'select.browser-default',
        {
          value,
          onchange: (event: Event) =>
            onChange((event.currentTarget as HTMLSelectElement).value as T),
        },
        options.map(([option, text]) =>
          m('option', { value: option, selected: option === value }, text),
        ),
      ),
    ]);
  }

  function input(
    label: string,
    value: string,
    onInput: (value: string) => void,
    type = 'text',
  ): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m('input.browser-default', {
        type,
        value,
        oninput: (event: Event) => onInput((event.currentTarget as HTMLInputElement).value),
      }),
    ]);
  }

  function checkbox(label: string, checked: boolean, onChange: (checked: boolean) => void) {
    return m('label.fm-rule-check', [
      m('input.browser-default', {
        type: 'checkbox',
        checked,
        onchange: (event: Event) => onChange((event.currentTarget as HTMLInputElement).checked),
      }),
      m('span', label),
    ]);
  }

  function button(label: string, onclick: () => void, disabled = false): m.Vnode {
    return m('button.btn-flat', { type: 'button', disabled, onclick }, label);
  }

  function scheduleFields(
    schedule: RuleSchedule,
    change: (schedule: RuleSchedule) => void,
  ): m.Children {
    return [
      select(
        t('rules', 'repeat'),
        schedule.type,
        [
          ['daily', t('rules', 'daily')],
          ['weekly', t('rules', 'weekly')],
          ['everyHours', t('rules', 'everyHours')],
        ],
        (type) => {
          const time = schedule.type === 'everyHours' ? '09:00' : schedule.time;
          if (type === 'daily') change({ type, time });
          else if (type === 'weekly') change({ type, weekday: 0, time });
          else change({ type, hours: 24 });
        },
      ),
      schedule.type === 'weekly'
        ? select(
            t('rules', 'day'),
            String(schedule.weekday),
            // 4 January 2027 is a Monday.
            Array.from(
              { length: 7 },
              (_, day) =>
                [
                  String(day),
                  new Date(2027, 0, 4 + day).toLocaleDateString(undefined, { weekday: 'long' }),
                ] as const,
            ),
            (day) => change({ ...schedule, weekday: Number(day) }),
          )
        : undefined,
      schedule.type === 'everyHours'
        ? input(
            t('rules', 'hours'),
            String(schedule.hours),
            (hours) => change({ ...schedule, hours: Math.max(1, Math.round(Number(hours)) || 1) }),
            'number',
          )
        : input(t('rules', 'time'), schedule.time, (time) => change({ ...schedule, time }), 'time'),
    ];
  }

  function triggerFields(
    trigger: RuleTrigger,
    folder: Location,
    change: (trigger: RuleTrigger) => void,
  ): m.Children {
    const kinds: readonly (readonly [OperationTriggerKind, string])[] = [
      ['copy', t('rules', 'kindCopy')],
      ['move', t('rules', 'kindMove')],
      ['createArchive', t('rules', 'kindArchive')],
      ['transformImages', t('rules', 'kindImages')],
      ['editPdf', t('rules', 'kindPdf')],
    ];
    return [
      select(
        t('rules', 'when'),
        trigger.type,
        TRIGGER_TYPES.map((type) => [type, t('rules', `trigger_${type}`)] as const),
        (type) => change(newTrigger(type, folder)),
      ),
      trigger.type === 'folder' || trigger.type === 'schedule'
        ? m('p.fm-geo-hint', trigger.folder.uri)
        : undefined,
      trigger.type === 'folder'
        ? checkbox(t('rules', 'subfolders'), trigger.includeSubfolders === true, (checked) =>
            change({ ...trigger, includeSubfolders: checked }),
          )
        : undefined,
      trigger.type === 'schedule'
        ? scheduleFields(trigger.schedule, (schedule) => change({ ...trigger, schedule }))
        : undefined,
      trigger.type === 'volumeMounted'
        ? input(t('rules', 'volume'), trigger.volume, (volume) => change({ ...trigger, volume }))
        : undefined,
      trigger.type === 'operationCompleted'
        ? select(t('rules', 'operation'), trigger.kind, kinds, (kind) =>
            change({ ...trigger, kind }),
          )
        : undefined,
    ];
  }

  function conditionFields(
    rule: AutomationRule,
    folder: Location,
    change: (rule: AutomationRule) => void,
  ): m.Children {
    const matches = [
      ['all', t('rules', 'all')],
      ['any', t('rules', 'any')],
    ] as const;
    const { conditions } = rule;
    const setGroups = (groups: AutomationRule['conditions']['groups']) =>
      change({ ...rule, conditions: { ...conditions, groups } });
    return [
      conditions.groups.length > 1
        ? select(t('rules', 'groupsMatch'), conditions.match, matches, (match) =>
            change({ ...rule, conditions: { ...conditions, match } }),
          )
        : undefined,
      conditions.groups.map((group, at) => {
        const setGroup = (next: typeof group) =>
          setGroups(conditions.groups.map((other, index) => (index === at ? next : other)));
        const setCondition = (index: number, next: RuleCondition | undefined) =>
          setGroup({
            ...group,
            conditions: group.conditions.flatMap((other, position) =>
              position !== index ? [other] : next === undefined ? [] : [next],
            ),
          });
        return m('fieldset.fm-recipe-step', { key: at }, [
          m('legend', t('rules', 'group')),
          select(t('rules', 'groupMatch'), group.match, matches, (match) =>
            setGroup({ ...group, match }),
          ),
          group.conditions.map((condition, index) => {
            const key = `${at}.${index}`;
            const label = t('rules', `condition_${condition.type}`);
            return [
              condition.type === 'kind'
                ? select(
                    label,
                    conditionText(condition),
                    [
                      ['file', t('rules', 'aFile')],
                      ['folder', t('rules', 'aFolder')],
                    ],
                    (value) => setCondition(index, updateCondition(condition, value)),
                  )
                : input(label, typed[key] ?? conditionText(condition), (value) => {
                    typed[key] = value;
                    setCondition(index, updateCondition(condition, value));
                  }),
              button(t('rules', 'remove'), () => {
                typed = {};
                setCondition(index, undefined);
              }),
            ];
          }),
          select<RuleCondition['type'] | ''>(
            t('rules', 'addCondition'),
            '',
            [
              ['', t('rules', 'choose')],
              ...CONDITION_TYPES.map((type) => [type, t('rules', `condition_${type}`)] as const),
            ],
            (type) => {
              if (type === '') return;
              setGroup({
                ...group,
                conditions: [...group.conditions, newCondition(type, folder)],
              });
            },
          ),
          button(t('rules', 'removeGroup'), () => {
            typed = {};
            setGroups(conditions.groups.filter((_, index) => index !== at));
          }),
        ]);
      }),
      button(t('rules', 'addGroup'), () =>
        setGroups([...conditions.groups, { match: 'all', conditions: [] }]),
      ),
    ];
  }

  function results(result: RuleDryRun): m.Children {
    const items = result.preview?.steps[0]?.items ?? [];
    return m('.fm-recipe-preview', [
      m('p', { role: 'status' }, t('rules', 'matches', result.files.length)),
      m(
        'table',
        m(
          'tbody',
          items
            .slice(0, 50)
            .map((item) =>
              m('tr', [
                m('td', item.from),
                m(
                  'td',
                  item.to == null ? '' : decodeURIComponent(item.to.uri.replace(/^file:\/\//, '')),
                ),
              ]),
            ),
        ),
      ),
      result.preview?.steps
        .flatMap((step) => step.problems)
        .map((problem) =>
          m(
            'p.fm-field-error',
            t('recipes', `problem_${problem.code}` as 'problem_notWritable', {
              subject: problem.subject ?? '',
            }),
          ),
        ),
    ]);
  }

  function editor(attrs: RulesDialogAttrs, rule: AutomationRule, folder: Location): m.Children {
    const change = (next: AutomationRule): void => {
      editing = next;
      dryRun = undefined;
    };
    const usable = unattendedRecipes(recipes);
    const problem = ruleProblem(rule, recipes);
    return [
      input(t('rules', 'name'), rule.name, (name) => change({ ...rule, name })),
      triggerFields(rule.trigger, folder, (trigger) => change({ ...rule, trigger })),
      conditionFields(rule, folder, change),
      select(
        t('rules', 'recipe'),
        rule.recipeId,
        [['', t('rules', 'choose')], ...usable.map((recipe) => [recipe.id, recipe.name] as const)],
        (recipeId) => change({ ...rule, recipeId }),
      ),
      usable.length === 0 ? m('p.fm-geo-hint', t('rules', 'noRecipes')) : undefined,
      select(
        t('recipes', 'nameTaken'),
        rule.conflictPolicy ?? 'renameNew',
        [
          ['renameNew', t('recipes', 'keepBoth')],
          ['skip', t('recipes', 'skip')],
          ['ask', t('recipes', 'ask')],
        ],
        (conflictPolicy) => change({ ...rule, conflictPolicy }),
      ),
      rule.trigger.type === 'schedule' || rule.trigger.type === 'volumeMounted'
        ? checkbox(t('rules', 'catchUp'), rule.catchUp === true, (catchUp) =>
            change({ ...rule, catchUp }),
          )
        : undefined,
      movesToTrash(usable.find((recipe) => recipe.id === rule.recipeId))
        ? checkbox(t('rules', 'allowTrash'), rule.allowTrash === true, (allowTrash) =>
            change({ ...rule, allowTrash }),
          )
        : undefined,
      problem === undefined ? undefined : m('p.fm-field-error', t('rules', problem)),
      dryRun === undefined ? undefined : results(dryRun),
      button(
        t('rules', 'dryRun'),
        () => {
          void attempt(async () => {
            dryRun = await attrs.client.dryRunRule(rule);
          });
        },
        problem !== undefined && problem !== 'agreeTrash',
      ),
      button(
        t('recipes', 'save'),
        () => {
          void attempt(async () => {
            await attrs.client.saveRule(rule);
            edit(undefined);
            await reload(attrs.client);
          });
        },
        problem !== undefined,
      ),
      button(t('button', 'cancel'), () => edit(undefined)),
    ];
  }

  function list(attrs: RulesDialogAttrs, folder: Location): m.Children {
    return [
      m('p.fm-geo-hint', t('rules', 'whileRunning')),
      rules.length === 0 ? m('p.fm-geo-hint', t('rules', 'none')) : undefined,
      rules.map((rule) => {
        const last = activity.find((entry) => entry.ruleId === rule.id);
        const recipe = recipes.find((candidate) => candidate.id === rule.recipeId);
        return m('.fm-recipe-row', { key: rule.id }, [
          checkbox(rule.name, rule.enabled, (enabled) => {
            // Enabling a rule that trashes needs the agreement the editor asks for.
            if (enabled && movesToTrash(recipe) && rule.allowTrash !== true) {
              edit({ ...rule, enabled });
              return;
            }
            void attempt(async () => {
              await attrs.client.saveRule({ ...rule, enabled });
              await reload(attrs.client);
            });
          }),
          rule.pausedReason == null ? undefined : m('span.fm-field-error', t('rules', 'paused')),
          m(
            'span.fm-geo-hint',
            last === undefined
              ? t('rules', 'neverRan')
              : `${formatDateTime(last.at)} · ${t('rules', `outcome_${last.outcome}`)} · ${t('rules', 'matches', last.files.length)}`,
          ),
          button(t('recipes', 'edit'), () => edit(structuredClone(rule))),
          button(t('recipes', 'export'), () => attrs.onCopy(exportRules([rule]))),
          button(t('recipes', 'delete'), () => {
            void attempt(async () => {
              await attrs.client.deleteRule(rule.id);
              await reload(attrs.client);
            });
          }),
        ]);
      }),
      button(t('rules', 'new'), () => edit(newRule(crypto.randomUUID(), folder, ''))),
      button(t('recipes', 'import'), () => {
        importText = '';
      }),
      importText === undefined
        ? undefined
        : [
            m('textarea.browser-default', {
              rows: 6,
              'aria-label': t('rules', 'importHint'),
              placeholder: t('rules', 'importHint'),
              value: importText,
              oninput: (event: Event) => {
                importText = (event.currentTarget as HTMLTextAreaElement).value;
              },
            }),
            button(
              t('recipes', 'import'),
              () => {
                const text = importText ?? '';
                void attempt(async () => {
                  await attrs.client.importRules(text);
                  importText = undefined;
                  await reload(attrs.client);
                });
              },
              importText.trim() === '',
            ),
          ],
    ];
  }

  return {
    view: ({ attrs }) => {
      if (attrs.request !== shown) {
        shown = attrs.request;
        edit(undefined);
        importText = undefined;
        if (attrs.request !== undefined) void reload(attrs.client);
      }
      return m(LazyModalPanel, {
        title: t('rules', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined
            ? undefined
            : m('.fm-rules', [
                failure === undefined
                  ? undefined
                  : m('p.fm-field-error', { role: 'alert' }, failure),
                editing === undefined
                  ? list(attrs, attrs.request.folder)
                  : editor(attrs, editing, attrs.request.folder),
              ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        buttons: [{ label: t('button', 'close'), onclick: attrs.onClose }],
      });
    },
  };
};
