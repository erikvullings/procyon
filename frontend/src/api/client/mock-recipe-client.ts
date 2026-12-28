import type { Recipe, RecipePreview, RecipeRequest, RecipeRun } from '../../models';
import type { RecipeClient } from './recipe-client';

/** In-memory recipes: enough to build and try the UI; nothing is moved or changed. */
export class MockRecipeClient implements RecipeClient {
  private recipes: Recipe[] = [];
  private readonly runs = new Map<string, RecipeRun>();

  listRecipes(): Promise<Recipe[]> {
    return Promise.resolve(structuredClone(this.recipes));
  }

  saveRecipe(recipe: Recipe): Promise<Recipe> {
    const index = this.recipes.findIndex((existing) => existing.id === recipe.id);
    if (index < 0) this.recipes.push(structuredClone(recipe));
    else this.recipes[index] = structuredClone(recipe);
    return Promise.resolve(recipe);
  }

  deleteRecipe(recipeId: string): Promise<void> {
    this.recipes = this.recipes.filter((recipe) => recipe.id !== recipeId);
    return Promise.resolve();
  }

  async importRecipes(document: string): Promise<Recipe[]> {
    const parsed = JSON.parse(document) as { recipes?: Recipe[] };
    const added = (parsed.recipes ?? []).map((recipe) => ({ ...recipe, id: crypto.randomUUID() }));
    for (const recipe of added) await this.saveRecipe(recipe);
    return added;
  }

  previewRecipe(request: RecipeRequest): Promise<RecipePreview> {
    const recipe = this.recipes.find((candidate) => candidate.id === request.recipeId);
    const items = request.context.selection.map((location) => ({
      from: decodeURIComponent(location.uri.split('/').pop() ?? location.uri),
    }));
    const steps = (recipe?.steps ?? []).map((step) => ({
      items,
      requiresConfirmation: step.type === 'trash',
      problems: [],
    }));
    return Promise.resolve({ steps, runnable: true });
  }

  runRecipe(request: RecipeRequest): Promise<RecipeRun> {
    const recipe = this.recipes.find((candidate) => candidate.id === request.recipeId);
    const steps = recipe?.steps.length ?? 0;
    const run: RecipeRun = {
      id: crypto.randomUUID(),
      name: recipe?.name ?? '',
      state: 'completed',
      step: Math.max(steps - 1, 0),
      steps,
      operations: [],
    };
    this.runs.set(run.id, run);
    return Promise.resolve(run);
  }

  getRecipeRun(runId: string): Promise<RecipeRun> {
    const run = this.runs.get(runId);
    return run === undefined ? Promise.reject(new Error('unknown run')) : Promise.resolve(run);
  }

  cancelRecipeRun(_runId: string): Promise<void> {
    return Promise.resolve();
  }
}
