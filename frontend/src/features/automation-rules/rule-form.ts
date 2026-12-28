import type { AutomationRule, Location, Recipe, RuleCondition, RuleTrigger } from '../../models';

/** Opens "Automation rules…" (task 0533). */
export const RULES_ACTION_ID = 'client.automationRules';

export const TRIGGER_TYPES: readonly RuleTrigger['type'][] = [
  'folder',
  'schedule',
  'volumeMounted',
  'operationCompleted',
];

export const CONDITION_TYPES: readonly RuleCondition['type'][] = [
  'nameGlob',
  'nameRegex',
  'extension',
  'size',
  'age',
  'kind',
  'tag',
  'camera',
  'location',
];

const MEGABYTE = 1_000_000;

export function newTrigger(type: RuleTrigger['type'], folder: Location): RuleTrigger {
  switch (type) {
    case 'folder':
      return { type, folder, includeSubfolders: false };
    case 'schedule':
      return { type, folder, schedule: { type: 'daily', time: '09:00' } };
    case 'volumeMounted':
      return { type, volume: '' };
    case 'operationCompleted':
      return { type, kind: 'copy' };
  }
}

export function newRule(id: string, folder: Location, recipeId: string): AutomationRule {
  return {
    id,
    name: '',
    enabled: false,
    trigger: newTrigger('folder', folder),
    conditions: { match: 'all', groups: [] },
    recipeId,
    conflictPolicy: 'renameNew',
    catchUp: false,
    allowTrash: false,
  };
}

export function newCondition(type: RuleCondition['type'], folder: Location): RuleCondition {
  switch (type) {
    case 'nameGlob':
    case 'nameRegex':
      return { type, pattern: '' };
    case 'extension':
      return { type, extensions: [] };
    case 'size':
      return { type };
    case 'age':
      return { type, field: 'modified' };
    case 'kind':
      return { type, folder: false };
    case 'tag':
      return { type, tag: '' };
    case 'camera':
      return { type, contains: '' };
    case 'location':
      return { type, under: folder };
  }
}

/** The condition's one editable value; sizes are in megabytes and ages in days. */
export function conditionText(condition: RuleCondition): string {
  switch (condition.type) {
    case 'nameGlob':
    case 'nameRegex':
      return condition.pattern;
    case 'extension':
      return condition.extensions.join(', ');
    case 'size':
      return condition.min === undefined ? '' : String(condition.min / MEGABYTE);
    case 'age':
      return condition.olderThanDays === undefined ? '' : String(condition.olderThanDays);
    case 'kind':
      return condition.folder ? 'folder' : 'file';
    case 'tag':
      return condition.tag;
    case 'camera':
      return condition.contains;
    case 'location':
      return condition.under.uri;
  }
}

export function updateCondition(condition: RuleCondition, text: string): RuleCondition {
  const number = Number(text);
  const count = text.trim() !== '' && Number.isFinite(number) && number >= 0 ? number : undefined;
  switch (condition.type) {
    case 'nameGlob':
    case 'nameRegex':
      return { ...condition, pattern: text };
    case 'extension':
      return {
        ...condition,
        extensions: text
          .split(',')
          .map((part) => part.trim().replace(/^\./, ''))
          .filter((part) => part !== ''),
      };
    case 'size':
      return {
        type: 'size',
        ...(count === undefined ? {} : { min: Math.round(count * MEGABYTE) }),
      };
    case 'age':
      return {
        type: 'age',
        field: condition.field,
        ...(count === undefined ? {} : { olderThanDays: Math.round(count) }),
      };
    case 'kind':
      return { ...condition, folder: text === 'folder' };
    case 'tag':
      return { ...condition, tag: text };
    case 'camera':
      return { ...condition, contains: text };
    case 'location':
      return { ...condition, under: { ...condition.under, uri: text } };
  }
}

/** Recipes a rule can run: none that asks for a folder or uses the other pane. */
export function unattendedRecipes(recipes: readonly Recipe[]): Recipe[] {
  return recipes.filter((recipe) =>
    recipe.steps.every(
      (step) =>
        (step.type !== 'move' && step.type !== 'copy') ||
        (step.target.base.type !== 'prompt' && step.target.base.type !== 'oppositePane'),
    ),
  );
}

export function movesToTrash(recipe: Recipe | undefined): boolean {
  return recipe?.steps.some((step) => step.type === 'trash') ?? false;
}

export type RuleFormProblem = 'needsName' | 'needsRecipe' | 'needsVolume' | 'agreeTrash';

/** What keeps the rule from being saved; the backend checks again. */
export function ruleProblem(
  rule: AutomationRule,
  recipes: readonly Recipe[],
): RuleFormProblem | undefined {
  if (rule.name.trim() === '') return 'needsName';
  const recipe = unattendedRecipes(recipes).find((candidate) => candidate.id === rule.recipeId);
  if (recipe === undefined) return 'needsRecipe';
  if (rule.trigger.type === 'volumeMounted' && rule.trigger.volume.trim() === '') {
    return 'needsVolume';
  }
  if (rule.enabled && rule.allowTrash !== true && movesToTrash(recipe)) return 'agreeTrash';
  return undefined;
}

export function exportRules(rules: readonly AutomationRule[]): string {
  return JSON.stringify({ schemaVersion: 1, rules }, undefined, 2);
}
