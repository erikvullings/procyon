import type { Recipe, RecipePreview, RecipeRequest, RecipeRun } from '../../models';

/** Automation recipes (task 0167). */
export interface RecipeClient {
  listRecipes(): Promise<Recipe[]>;
  saveRecipe(recipe: Recipe): Promise<Recipe>;
  deleteRecipe(recipeId: string): Promise<void>;
  importRecipes(document: string): Promise<Recipe[]>;
  /** What each step would do; nothing is changed. */
  previewRecipe(request: RecipeRequest): Promise<RecipePreview>;
  runRecipe(request: RecipeRequest): Promise<RecipeRun>;
  getRecipeRun(runId: string): Promise<RecipeRun>;
  cancelRecipeRun(runId: string): Promise<void>;
}
