import m from 'mithril';
import { t } from '../../i18n';
import type { CommandAssessment, CommandDangerKind, CommandEffects } from '../../models';

/**
 * What the backend found a shell command does (task 0429), one line per kind of effect. The UI
 * only words what the backend sends: nothing here reads a command line.
 */
export function effectLines(effects: CommandEffects): string[] {
  if (!effects.readable) return [t('terminal', 'effectsUnreadable')];
  const lines: string[] = [];
  if (effects.programs.length > 0) {
    lines.push(t('terminal', 'effectsRuns', { programs: effects.programs.join(', ') }));
  }
  if (effects.privilege) lines.push(t('terminal', 'effectsPrivilege'));
  if (effects.deletes.length > 0) {
    lines.push(t('terminal', 'effectsDeletes', { paths: effects.deletes.join(', ') }));
  }
  if (effects.writes.length > 0) {
    lines.push(t('terminal', 'effectsWrites', { paths: effects.writes.join(', ') }));
  }
  if (effects.network) lines.push(t('terminal', 'effectsNetwork'));
  for (const script of effects.scripts) {
    const name =
      script.path == null
        ? t('terminal', 'scriptInline', {
            language: script.language === 'python' ? 'Python' : 'Node',
          })
        : script.path;
    if (script.readOnly) {
      lines.push(t('terminal', 'scriptReadOnly', { name }));
      continue;
    }
    const parts: string[] = [];
    if (!script.known) parts.push(t('terminal', 'scriptUnknown'));
    if (script.dynamicCode) parts.push(t('terminal', 'scriptDynamic'));
    if (script.deletes) parts.push(t('terminal', 'scriptDeletes'));
    if (script.writes) parts.push(t('terminal', 'scriptWrites'));
    if (script.network) parts.push(t('terminal', 'scriptNetwork'));
    if (script.subprocess) parts.push(t('terminal', 'scriptSubprocess'));
    if (script.outsideFolder) parts.push(t('terminal', 'scriptOutside'));
    if (script.modules.length > 0) {
      parts.push(t('terminal', 'scriptModules', { modules: script.modules.join(', ') }));
    }
    lines.push(t('terminal', 'scriptEffects', { name, effects: parts.join('; ') }));
  }
  if (
    effects.deletes.length === 0 &&
    effects.writes.length === 0 &&
    !effects.network &&
    !effects.privilege &&
    effects.scripts.length === 0
  ) {
    lines.push(t('terminal', 'effectsNone'));
  }
  return lines;
}

/** Why a command still asks in auto-approve mode, in words. */
export function dangerText(kind: CommandDangerKind): string {
  switch (kind) {
    case 'home':
      return t('terminal', 'dangerHome');
    case 'system':
      return t('terminal', 'dangerSystem');
    case 'workingFolder':
      return t('terminal', 'dangerWorkingFolder');
    case 'unresolved':
      return t('terminal', 'dangerUnresolved');
    case 'disk':
      return t('terminal', 'dangerDisk');
    case 'privilege':
      return t('terminal', 'dangerPrivilege');
    case 'power':
      return t('terminal', 'dangerPower');
    case 'remoteScript':
      return t('terminal', 'dangerRemoteScript');
    case 'forkBomb':
      return t('terminal', 'dangerForkBomb');
    case 'unparsed':
      return t('terminal', 'dangerUnparsed');
  }
}

/** Whether the command runs in the operating-system sandbox, in words; nothing where that is no question. */
export function sandboxText(sandboxed: boolean | null | undefined): string | undefined {
  if (sandboxed == null) return undefined;
  return t('terminal', sandboxed ? 'sandboxedRuns' : 'unsandboxedRuns');
}

/** The list of what a command does, under the command on an approval. */
export function effectsList(assessment: CommandAssessment, selector: string): m.Vnode {
  return m(
    `ul${selector}`,
    { 'aria-label': t('terminal', 'effectsTitle') },
    effectLines(assessment.effects).map((line) => m('li', line)),
  );
}
