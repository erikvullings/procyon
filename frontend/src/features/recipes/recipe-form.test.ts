import { describe, expect, it } from 'vitest';
import type { Recipe } from '../../models';
import {
  duplicateOf,
  exportRecipes,
  moveStep,
  needsConfirmation,
  newStep,
  promptNames,
  recipeProblem,
} from './recipe-form';

const recipe: Recipe = {
  id: '1',
  name: 'Invoices',
  steps: [
    { type: 'rename', template: '{date} {name}.{ext}' },
    { type: 'move', target: { base: { type: 'prompt', name: 'archive' } } },
  ],
};

describe('recipe form', () => {
  it('says what keeps a recipe from being saved', () => {
    expect(recipeProblem({ ...recipe, name: ' ' })).toBe('needsName');
    expect(recipeProblem({ ...recipe, steps: [] })).toBe('needsStep');
    expect(recipeProblem({ ...recipe, steps: [{ type: 'trash' }, newStep('copy')] })).toBe(
      'trashLast',
    );
    expect(recipeProblem({ ...recipe, steps: [{ type: 'rename', template: 'a/b' }] })).toBe(
      'badName',
    );
    expect(recipeProblem(recipe)).toBeUndefined();
  });

  it('asks each prompted folder once', () => {
    const again = { ...recipe, steps: [...recipe.steps, ...recipe.steps] };

    expect(promptNames(again)).toEqual(['archive']);
  });

  it('needs a yes only for the trash', () => {
    expect(needsConfirmation(recipe)).toBe(false);
    expect(needsConfirmation({ ...recipe, steps: [{ type: 'trash' }] })).toBe(true);
  });

  it('copies a recipe under its own identity', () => {
    const copy = duplicateOf(recipe, '2', 'Invoices (copy)');

    expect(copy).toEqual({ ...recipe, id: '2', name: 'Invoices (copy)' });
    expect(copy.steps).not.toBe(recipe.steps);
  });

  it('exports the versioned document that import reads', () => {
    expect(JSON.parse(exportRecipes([recipe]))).toEqual({ schemaVersion: 1, recipes: [recipe] });
  });

  it('moves steps without losing any', () => {
    expect(moveStep(recipe, 1, -1).steps.map((step) => step.type)).toEqual(['move', 'rename']);
    expect(moveStep(recipe, 0, -1)).toEqual(recipe);
  });

  it('starts a new move next to the items', () => {
    expect(newStep('move')).toEqual({
      type: 'move',
      target: { base: { type: 'sameFolder' }, subPath: '' },
    });
  });
});
