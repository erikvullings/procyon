import m, { type FactoryComponent } from 'mithril';
import { NumberInput, Select, TextInput } from 'mithril-materialized';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { errorText, t } from '../../i18n';
import type { MultiRenamePreset } from '../../models';
import {
  type CaseTransform,
  canApplyRenamePlan,
  EMPTY_MULTI_RENAME_RULES,
  type MultiRenameRules,
  metadataTokensIn,
  proposeRenames,
  type RenameProposal,
  type RenameTarget,
  type SequenceRule,
  validateSearchPattern,
} from './multi-rename-rules';

/** Backend-resolved metadata token values per entry id (task 0267). */
export interface MetadataResolution {
  readonly values: ReadonlyMap<string, Readonly<Record<string, string>>>;
  readonly unknownTokens: readonly string[];
}

export interface MultiRenameDialogAttrs {
  readonly open: boolean;
  /** The current selection, in the order rules such as the sequence counter are applied. */
  readonly entries: readonly RenameTarget[];
  /** Every other name in the same directory, excluding the entries being renamed. */
  readonly existingSiblingNames: ReadonlySet<string>;
  /**
   * Resolves audio-tag and EXIF tokens for the entries; absent where the host cannot read file
   * metadata, in which case metadata tokens are reported as missing.
   */
  readonly resolveMetadata?: (
    entryIds: readonly string[],
    tokens: readonly string[],
  ) => Promise<MetadataResolution>;
  /**
   * Asks the backend what would stop the changed renames (destination name rules, names that
   * already exist); absent where the host cannot (task 0524). Problems are matched by entry id.
   */
  readonly validateNames?: (
    renamed: readonly { id: string; newName: string }[],
  ) => Promise<readonly { id: string; kind: string }[]>;
  readonly presets: readonly MultiRenamePreset[];
  readonly onPresetsChange: (presets: readonly MultiRenamePreset[]) => Promise<void>;
  readonly onApply: (
    renamed: readonly { id: string; newName: string }[],
    options: { readonly allowPartial: boolean },
  ) => void;
  readonly onCancel: () => void;
}

/**
 * Moves focus away from the input before the modal closes, so the browser
 * never has to apply aria-hidden to an ancestor of the focused element.
 */
function blurActive(): void {
  const active = document.activeElement;
  if (active instanceof HTMLElement) active.blur();
}

function collisionLabel(proposal: RenameProposal, serverKind?: string): string | undefined {
  if (proposal.metadataPending === true) return t('metadataRename', 'reading');
  if (proposal.missingMetadata !== undefined) {
    return t('metadataRename', 'missingFields', { fields: proposal.missingMetadata.join(', ') });
  }
  if (proposal.invalidNameReason !== undefined) return proposal.invalidNameReason;
  if (proposal.collision === 'plan') return t('multiRename', 'collidesPlan');
  if (proposal.collision === 'existing') return t('multiRename', 'collidesExisting');
  if (serverKind !== undefined) return serverProblemLabel(serverKind);
  return undefined;
}

function serverProblemLabel(kind: string): string {
  switch (kind) {
    case 'empty':
      return t('multiRename', 'problemEmpty');
    case 'tooLong':
      return t('multiRename', 'problemTooLong');
    case 'forbiddenCharacter':
      return t('multiRename', 'problemForbiddenCharacter');
    case 'reservedName':
      return t('multiRename', 'problemReservedName');
    case 'trailingDotOrSpace':
      return t('multiRename', 'problemTrailingDotOrSpace');
    case 'duplicateTarget':
      return t('multiRename', 'collidesPlan');
    default:
      return t('multiRename', 'collidesExisting');
  }
}

/** The F2 multi-selection rename dialog (task 0072), modeled on Total Commander's tool. */
export const MultiRenameDialog: FactoryComponent<MultiRenameDialogAttrs> = () => {
  let rules: MultiRenameRules = EMPTY_MULTI_RENAME_RULES;
  let wasOpen = false;
  let presetError: string | undefined;
  let selectedPresetName = '';
  let presetMutationPending = false;
  /** What the loaded metadata was resolved for; a change triggers a debounced re-read. */
  let metadataKey = '';
  let metadataTimer: ReturnType<typeof setTimeout> | undefined;
  let metadata: ReadonlyMap<string, Readonly<Record<string, string>>> | undefined;
  let unknownTokens: readonly string[] = [];
  let metadataError: string | undefined;
  /** What the backend check was asked for, and its answer (task 0524). */
  let validationKey = '';
  let validationTimer: ReturnType<typeof setTimeout> | undefined;
  let validationPending = false;
  /** Keep the finished renames when one fails (task 0524); off means all or nothing. */
  let allowPartial = false;
  let serverProblems: ReadonlyMap<string, string> = new Map();

  /** Asks the backend about the changed renames after a short pause in typing. */
  function syncValidation(attrs: MultiRenameDialogAttrs, plan: readonly RenameProposal[]): void {
    const renamed = plan
      .filter((proposal) => proposal.changed)
      .map((proposal) => ({ id: proposal.id, newName: proposal.newName }));
    const key = renamed.map((item) => `${item.id}=${item.newName}`).join('\u0000');
    if (key === validationKey) return;
    validationKey = key;
    serverProblems = new Map();
    if (validationTimer !== undefined) clearTimeout(validationTimer);
    const validate = attrs.validateNames;
    if (validate === undefined || renamed.length === 0) {
      validationPending = false;
      return;
    }
    validationPending = true;
    validationTimer = setTimeout(() => {
      void validate(renamed)
        .then((problems) => {
          if (validationKey !== key) return;
          serverProblems = new Map(problems.map((problem) => [problem.id, problem.kind]));
        })
        .catch(() => {
          // The backend check is advisory: the operation re-checks and reports itself.
          if (validationKey !== key) return;
          serverProblems = new Map();
        })
        .finally(() => {
          if (validationKey !== key) return;
          validationPending = false;
          m.redraw();
        });
    }, 250);
  }

  function reset(): void {
    validationKey = '';
    validationPending = false;
    allowPartial = false;
    serverProblems = new Map();
    if (validationTimer !== undefined) clearTimeout(validationTimer);
    rules = EMPTY_MULTI_RENAME_RULES;
    presetError = undefined;
    selectedPresetName = '';
    metadataKey = '';
    metadata = undefined;
    unknownTokens = [];
    metadataError = undefined;
    if (metadataTimer !== undefined) clearTimeout(metadataTimer);
  }

  /** Re-reads metadata when the tokens in the masks or the selection changed. */
  function syncMetadata(attrs: MultiRenameDialogAttrs): readonly string[] {
    const tokens = metadataTokensIn(rules);
    const key = `${tokens.join('\u0000')}|${attrs.entries.map((entry) => entry.id).join(',')}`;
    if (key === metadataKey) return tokens;
    metadataKey = key;
    metadata = undefined;
    unknownTokens = [];
    metadataError = undefined;
    if (metadataTimer !== undefined) clearTimeout(metadataTimer);
    if (tokens.length === 0) return tokens;
    if (attrs.resolveMetadata === undefined) {
      metadata = new Map();
      return tokens;
    }
    const resolve = attrs.resolveMetadata;
    metadataTimer = setTimeout(() => {
      void resolve(
        attrs.entries.map((entry) => entry.id),
        tokens,
      )
        .then((resolution) => {
          if (metadataKey !== key) return;
          metadata = resolution.values;
          unknownTokens = resolution.unknownTokens;
        })
        .catch((error: unknown) => {
          if (metadataKey !== key) return;
          metadata = new Map();
          metadataError = t('metadataRename', 'readFailed', {
            message: errorText(error),
          });
        })
        .finally(() => m.redraw());
    }, 250);
    return tokens;
  }

  function savePreset(attrs: MultiRenameDialogAttrs): void {
    if (presetMutationPending) return;
    const name = window.prompt(t('multiRename', 'presetNamePrompt'))?.trim();
    if (!name) return;
    const existingIndex = attrs.presets.findIndex((preset) => preset.name === name);
    if (
      existingIndex >= 0 &&
      !window.confirm(t('multiRename', 'overwritePresetPrompt', { name }))
    ) {
      return;
    }
    const preset: MultiRenamePreset = {
      name,
      rules: { ...rules, sequence: { ...rules.sequence } },
    };
    const presets =
      existingIndex < 0
        ? [...attrs.presets, preset]
        : attrs.presets.map((current, index) => (index === existingIndex ? preset : current));
    presetMutationPending = true;
    void attrs
      .onPresetsChange(presets)
      .then(() => {
        selectedPresetName = name;
        presetError = undefined;
      })
      .catch(() => {
        presetError = t('multiRename', 'savePresetFailed');
      })
      .finally(() => {
        presetMutationPending = false;
        m.redraw();
      });
  }

  function deletePreset(attrs: MultiRenameDialogAttrs): void {
    if (selectedPresetName.length === 0 || presetMutationPending) return;
    const presets = attrs.presets.filter((preset) => preset.name !== selectedPresetName);
    presetMutationPending = true;
    void attrs
      .onPresetsChange(presets)
      .then(() => {
        selectedPresetName = '';
        presetError = undefined;
      })
      .catch(() => {
        presetError = t('multiRename', 'savePresetFailed');
      })
      .finally(() => {
        presetMutationPending = false;
        m.redraw();
      });
  }

  function update(patch: Partial<MultiRenameRules>): void {
    rules = { ...rules, ...patch };
  }

  function updateSequence(patch: Partial<SequenceRule>): void {
    update({ sequence: { ...rules.sequence, ...patch } });
  }

  function hasPersistableSequence(): boolean {
    return (
      Number.isSafeInteger(rules.sequence.start) &&
      Number.isSafeInteger(rules.sequence.step) &&
      Number.isSafeInteger(rules.sequence.padding) &&
      rules.sequence.padding >= 0 &&
      rules.sequence.padding <= 4_294_967_295
    );
  }

  function cancel(attrs: MultiRenameDialogAttrs): void {
    blurActive();
    attrs.onCancel();
  }

  function apply(attrs: MultiRenameDialogAttrs, plan: readonly RenameProposal[]): void {
    if (!canApplyRenamePlan(plan) || validationPending || serverProblems.size > 0) return;
    blurActive();
    attrs.onApply(
      plan
        .filter((proposal) => proposal.changed)
        .map((proposal) => ({ id: proposal.id, newName: proposal.newName })),
      { allowPartial },
    );
  }

  return {
    view: ({ attrs }) => {
      // ModalPanel keeps this component permanently mounted and only toggles CSS visibility, so
      // reset state on the false->true open transition here (synchronously, before rendering)
      // rather than in onupdate, which would only take effect on a subsequent redraw.
      if (attrs.open && !wasOpen) reset();
      wasOpen = attrs.open;

      const searchError = validateSearchPattern(rules.search, rules.useRegex);
      const tokens = syncMetadata(attrs);
      const entries =
        tokens.length === 0
          ? attrs.entries
          : attrs.entries.map((entry) => ({
              ...entry,
              metadata: metadata === undefined ? undefined : (metadata.get(entry.id) ?? {}),
            }));
      const plan =
        searchError === undefined
          ? proposeRenames(entries, rules, attrs.existingSiblingNames)
          : attrs.entries.map((entry) => ({
              id: entry.id,
              oldName: entry.name,
              newName: entry.name,
              changed: false,
            }));
      syncValidation(attrs, plan);
      const canApply =
        searchError === undefined &&
        canApplyRenamePlan(plan) &&
        !validationPending &&
        serverProblems.size === 0;

      return m(LazyModalPanel, {
        id: 'multi-rename-dialog',
        title: t('multiRename', 'title', { count: attrs.entries.length }),
        className: 'fm-multi-rename-modal',
        fixedFooter: true,
        description: m('.fm-multi-rename-body', [
          m('.fm-multi-rename-presets', [
            m('label', { for: 'multi-rename-preset' }, t('multiRename', 'preset')),
            m(
              'select#multi-rename-preset.browser-default',
              {
                value: selectedPresetName,
                onchange: (event: Event) => {
                  const name = (event.currentTarget as HTMLSelectElement).value;
                  selectedPresetName = name;
                  const preset = attrs.presets.find((candidate) => candidate.name === name);
                  if (preset !== undefined) {
                    rules = { ...preset.rules, sequence: { ...preset.rules.sequence } };
                  }
                },
              },
              [
                m('option', { key: '', value: '' }, t('multiRename', 'choosePreset')),
                ...attrs.presets.map((preset) =>
                  m('option', { key: preset.name, value: preset.name }, preset.name),
                ),
              ],
            ),
            m(
              'button.btn-flat',
              {
                type: 'button',
                disabled: selectedPresetName.length === 0 || presetMutationPending,
                onclick: () => deletePreset(attrs),
              },
              t('multiRename', 'deletePreset'),
            ),
          ]),
          m('.ignored-fm-multi-rename-rules', [
            m(
              'div',
              {
                style: {
                  border: '1px solid var(--fm-border)',
                  borderRadius: '4px',
                  paddingTop: '8px',
                },
              },
              [
                m(
                  '.row',
                  { style: { marginBottom: '8px' } },
                  m(TextInput, {
                    id: 'multi-rename-name-mask',
                    label: t('multiRename', 'nameMask'),
                    helperText: `${t('multiRename', 'nameMaskHelp')} ${t('metadataRename', 'tokensHelp')}`,
                    className: 'col s8',
                    value: rules.nameMask,
                    oninput: (nameMask) => {
                      update({ nameMask });
                    },
                  }),
                  m(TextInput, {
                    id: 'multi-rename-extension-mask',
                    label: t('multiRename', 'extension'),
                    helperText: t('multiRename', 'extensionHelp'),
                    className: 'col s4',
                    value: rules.extensionMask,
                    oninput: (extensionMask) => {
                      update({ extensionMask });
                    },
                  }),

                  m(NumberInput, {
                    id: 'multi-rename-sequence-start',
                    label: t('multiRename', 'counterStart'),
                    className: 'col s4',
                    value: rules.sequence.start,
                    step: 1,
                    oninput: (start) => {
                      updateSequence({ start });
                    },
                  }),
                  m(NumberInput, {
                    id: 'multi-rename-sequence-step',
                    label: t('multiRename', 'stepBy'),
                    className: 'col s4',
                    value: rules.sequence.step,
                    step: 1,
                    oninput: (step) => {
                      updateSequence({ step });
                    },
                  }),
                  m(NumberInput, {
                    id: 'multi-rename-sequence-padding',
                    label: t('multiRename', 'digits'),
                    className: 'col s4',
                    value: rules.sequence.padding,
                    min: 0,
                    max: 4_294_967_295,
                    step: 1,
                    oninput: (padding) => {
                      updateSequence({ padding });
                    },
                  }),
                ),
              ],
            ),
            m(
              'div',
              {
                style: {
                  border: '1px solid var(--fm-border)',
                  borderRadius: '4px',
                  paddingTop: '8px',
                  marginTop: '12px',
                },
              },
              m(
                '.row',
                { style: { marginBottom: '8px' } },
                m(TextInput, {
                  id: 'multi-rename-search',
                  label: t('multiRename', 'searchFor'),
                  className: 'col s4',
                  value: rules.search,
                  oninput: (search) => {
                    update({ search });
                  },
                }),
                m(TextInput, {
                  id: 'multi-rename-replace',
                  label: t('multiRename', 'replaceWith'),
                  className: 'col s4',
                  value: rules.replace,
                  oninput: (replace) => {
                    update({ replace });
                  },
                }),
                tickBox({
                  id: 'multi-rename-use-regex',
                  label: t('multiRename', 'useRegex'),
                  className: 'col s4',
                  checked: rules.useRegex,
                  onToggle: (useRegex) => {
                    update({ useRegex });
                  },
                }),
              ),
              searchError === undefined ? undefined : m('.fm-field-error', searchError),
            ),
            tickBox({
              id: 'multi-rename-allow-partial',
              label: t('multiRename', 'allowPartial'),
              checked: allowPartial,
              onToggle: (checked) => {
                allowPartial = checked;
              },
            }),
            metadataError === undefined ? undefined : m('.fm-field-error', metadataError),
            unknownTokens.length === 0
              ? undefined
              : m(
                  '.fm-field-error',
                  t('metadataRename', 'unknownTokens', { tokens: unknownTokens.join(', ') }),
                ),

            m(
              '.row',
              {
                style: {
                  border: '1px solid var(--fm-border)',
                  borderRadius: '4px',
                  padding: '8px 0',
                  margin: '12px auto 8px auto',
                },
              },
              m(Select, {
                id: 'multi-rename-case',
                label: t('multiRename', 'case'),
                options: [
                  { id: 'unchanged', label: t('multiRename', 'caseUnchanged') },
                  { id: 'upper', label: t('multiRename', 'caseUpper') },
                  { id: 'lower', label: t('multiRename', 'caseLower') },
                  { id: 'title', label: t('multiRename', 'caseTitle') },
                ],
                checkedId: rules.caseTransform,
                onchange: (v) => update({ caseTransform: v[0] as CaseTransform }),
              }),
            ),
          ]),
          m('.fm-multi-rename-preview-container', [
            m('table.fm-multi-rename-preview', [
              m(
                'thead',
                m('tr', [
                  m('th', t('multiRename', 'oldName')),
                  m('th', t('multiRename', 'newName')),
                ]),
              ),
              m(
                'tbody',
                plan.map((proposal) => {
                  const problem = collisionLabel(proposal, serverProblems.get(proposal.id));
                  return m(
                    'tr',
                    {
                      key: proposal.id,
                      className: problem === undefined ? undefined : 'fm-multi-rename-row--problem',
                    },
                    [
                      m('td', proposal.oldName),
                      m('td', [
                        proposal.newName,
                        problem === undefined ? undefined : m('.fm-field-error', problem),
                      ]),
                    ],
                  );
                }),
              ),
            ]),
          ]),
          presetError === undefined ? undefined : m('.fm-field-error', presetError),
        ]),
        isOpen: attrs.open,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) cancel(attrs);
        },
        buttons: [
          { label: t('button', 'cancel'), onclick: () => cancel(attrs) },
          {
            label: t('multiRename', 'saveAsPreset'),
            disabled: presetMutationPending || !hasPersistableSequence(),
            onclick: () => savePreset(attrs),
          },
          {
            label: t('multiRename', 'rename'),
            disabled: !canApply,
            onclick: () => apply(attrs, plan),
          },
        ],
      });
    },
  };
};
