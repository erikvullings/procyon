import type { Recipe, RecipeStep, RecipeStepType } from '../../models';
import { EMAIL_TRANSFORM } from '../image-batch/image-batch-form';

/** Opens "Recipes…" (task 0167). */
export const RECIPES_ACTION_ID = 'client.recipes';

export const STEP_TYPES: readonly RecipeStepType[] = [
  'rename',
  'move',
  'copy',
  'compress',
  'transformImages',
  'editPdf',
  'trash',
];

export function newStep(type: RecipeStepType): RecipeStep {
  switch (type) {
    case 'rename':
      return { type, template: '{date} {name}.{ext}' };
    case 'move':
    case 'copy':
      return { type, target: { base: { type: 'sameFolder' }, subPath: '' } };
    case 'compress':
      return { type, name: '{name}.zip' };
    case 'transformImages':
      return { type, transform: EMAIL_TRANSFORM };
    case 'editPdf':
      return { type, edit: { action: 'compress', compression: 'email' } };
    case 'trash':
      return { type };
  }
}

export function newRecipe(id: string, name: string): Recipe {
  return { id, name, steps: [], conflictPolicy: 'ask', onFailure: 'stop' };
}

const INVALID_NAME = /[/\\:*?"<>|\p{Cc}]/u;

export type RecipeFormProblem = 'needsName' | 'needsStep' | 'trashLast' | 'badName';

/** What keeps the recipe from being saved; the backend checks again. */
export function recipeProblem(recipe: Recipe): RecipeFormProblem | undefined {
  if (recipe.name.trim() === '') return 'needsName';
  if (recipe.steps.length === 0) return 'needsStep';
  for (const [index, step] of recipe.steps.entries()) {
    if (step.type === 'trash' && index !== recipe.steps.length - 1) return 'trashLast';
    const name =
      step.type === 'rename' ? step.template : step.type === 'compress' ? step.name : undefined;
    if (name !== undefined && (name.trim() === '' || INVALID_NAME.test(name))) return 'badName';
  }
  return undefined;
}

/** Folders the recipe asks for when it runs. */
export function promptNames(recipe: Recipe): string[] {
  const names = recipe.steps.flatMap((step) =>
    (step.type === 'move' || step.type === 'copy') && step.target.base.type === 'prompt'
      ? [step.target.base.name]
      : [],
  );
  return [...new Set(names)];
}

export function needsConfirmation(recipe: Recipe): boolean {
  return recipe.steps.some((step) => step.type === 'trash');
}

export function duplicateOf(recipe: Recipe, id: string, name: string): Recipe {
  return { ...structuredClone(recipe), id, name };
}

export function exportRecipes(recipes: readonly Recipe[]): string {
  return JSON.stringify({ schemaVersion: 1, recipes }, undefined, 2);
}

export function moveStep(recipe: Recipe, index: number, by: -1 | 1): Recipe {
  const steps = [...recipe.steps];
  const step = steps[index];
  const other = steps[index + by];
  if (step === undefined || other === undefined) return recipe;
  steps[index] = other;
  steps[index + by] = step;
  return { ...recipe, steps };
}
