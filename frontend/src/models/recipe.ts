/** Automation recipes (task 0167); mirrors the backend's schema version 1. */
import type { ImageTransform } from './image-transform';
import type { Location } from './location';
import type { PdfEdit } from './pdf-edit';

export type RecipeBase =
  | { type: 'sameFolder' }
  | { type: 'activePane' }
  | { type: 'oppositePane' }
  | { type: 'folder'; location: Location }
  | { type: 'prompt'; name: string };

export interface RecipeTarget {
  base: RecipeBase;
  subPath?: string;
}

export type RecipeStep =
  | { type: 'rename'; template: string }
  | { type: 'move'; target: RecipeTarget }
  | { type: 'copy'; target: RecipeTarget }
  | { type: 'trash' }
  | { type: 'compress'; name: string }
  | { type: 'transformImages'; transform: ImageTransform }
  | { type: 'editPdf'; edit: PdfEdit };

export type RecipeStepType = RecipeStep['type'];

export interface Recipe {
  id: string;
  name: string;
  steps: RecipeStep[];
  conflictPolicy?: 'ask' | 'skip' | 'renameNew';
  onFailure?: 'stop' | 'continue';
}

export interface RecipeContext {
  selection: Location[];
  active?: Location;
  opposite?: Location;
  folders?: Record<string, Location>;
}

export interface RecipeRequest {
  recipeId: string;
  context: RecipeContext;
  confirmed?: boolean;
}

export interface RecipeProblem {
  code: string;
  subject?: string;
}

export interface RecipePlannedStep {
  items: { from: string; to?: Location | null }[];
  requiresConfirmation: boolean;
  problems: RecipeProblem[];
}

export interface RecipePreview {
  steps: RecipePlannedStep[];
  runnable: boolean;
}

export interface RecipeRun {
  id: string;
  name: string;
  state: 'running' | 'completed' | 'failed' | 'cancelled';
  /** Zero-based step in progress, or the last one reached. */
  step: number;
  steps: number;
  operations: string[];
  problem?: RecipeProblem | null;
}
