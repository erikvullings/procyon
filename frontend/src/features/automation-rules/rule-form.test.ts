import { describe, expect, it } from 'vitest';
import type { AutomationRule, Location, Recipe } from '../../models';
import {
  conditionText,
  exportRules,
  newCondition,
  newRule,
  newTrigger,
  ruleProblem,
  unattendedRecipes,
  updateCondition,
} from './rule-form';

const folder: Location = { providerId: 'local', uri: 'file:///in' };

const recipe: Recipe = {
  id: 'r',
  name: 'File',
  steps: [{ type: 'move', target: { base: { type: 'sameFolder' }, subPath: 'done' } }],
};

const rule: AutomationRule = { ...newRule('1', folder, 'r'), name: 'Invoices' };

describe('rule form', () => {
  it('starts a rule disabled, watching the folder at hand', () => {
    expect(rule.enabled).toBe(false);
    expect(rule.trigger).toEqual({ type: 'folder', folder, includeSubfolders: false });
  });

  it('says what keeps a rule from being saved', () => {
    expect(ruleProblem({ ...rule, name: '' }, [recipe])).toBe('needsName');
    expect(ruleProblem({ ...rule, recipeId: 'gone' }, [recipe])).toBe('needsRecipe');
    expect(
      ruleProblem({ ...rule, trigger: { type: 'volumeMounted', volume: ' ' } }, [recipe]),
    ).toBe('needsVolume');
    const binned: Recipe = { ...recipe, steps: [{ type: 'trash' }] };
    expect(ruleProblem({ ...rule, enabled: true }, [binned])).toBe('agreeTrash');
    expect(ruleProblem({ ...rule, enabled: true, allowTrash: true }, [binned])).toBeUndefined();
    expect(ruleProblem(rule, [recipe])).toBeUndefined();
  });

  it('offers only recipes that need nobody to answer', () => {
    const asks: Recipe = {
      id: 'a',
      name: 'Ask',
      steps: [{ type: 'copy', target: { base: { type: 'oppositePane' } } }],
    };

    expect(unattendedRecipes([recipe, asks])).toEqual([recipe]);
  });

  it('reads and writes a condition as one line of text', () => {
    const extensions = updateCondition(newCondition('extension', folder), 'pdf, .docx');
    expect(extensions).toEqual({ type: 'extension', extensions: ['pdf', 'docx'] });
    expect(conditionText(extensions)).toBe('pdf, docx');
    const size = updateCondition(newCondition('size', folder), '10');
    expect(size).toEqual({ type: 'size', min: 10_000_000 });
    expect(conditionText(size)).toBe('10');
    expect(updateCondition(newCondition('age', folder), '7')).toEqual({
      type: 'age',
      field: 'modified',
      olderThanDays: 7,
    });
  });

  it('keeps the folder when the trigger changes to a schedule', () => {
    expect(newTrigger('schedule', folder)).toEqual({
      type: 'schedule',
      folder,
      schedule: { type: 'daily', time: '09:00' },
    });
  });

  it('exports the versioned document that import reads', () => {
    expect(JSON.parse(exportRules([rule]))).toEqual({ schemaVersion: 1, rules: [rule] });
  });
});
