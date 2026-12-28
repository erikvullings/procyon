/** Automation rules (task 0533): a trigger, conditions and the recipe to run. */
import type { Location } from './location';
import type { Recipe, RecipePreview } from './recipe';

export type RuleSchedule =
  | { type: 'daily'; time: string }
  | { type: 'weekly'; weekday: number; time: string }
  | { type: 'everyHours'; hours: number };

/** Extracting an archive is a copy out of it. */
export type OperationTriggerKind =
  | 'copy'
  | 'move'
  | 'createArchive'
  | 'transformImages'
  | 'editPdf';

export type RuleTrigger =
  | { type: 'folder'; folder: Location; includeSubfolders?: boolean }
  | { type: 'schedule'; folder: Location; schedule: RuleSchedule }
  | { type: 'volumeMounted'; volume: string }
  | { type: 'operationCompleted'; kind: OperationTriggerKind };

export type RuleCondition =
  | { type: 'nameGlob'; pattern: string }
  | { type: 'nameRegex'; pattern: string }
  | { type: 'extension'; extensions: string[] }
  | { type: 'size'; min?: number; max?: number }
  | {
      type: 'age';
      field: 'modified' | 'created';
      olderThanDays?: number;
      newerThanDays?: number;
    }
  | { type: 'kind'; folder: boolean }
  | { type: 'tag'; tag: string }
  | { type: 'camera'; contains: string }
  | { type: 'location'; under: Location };

export type RuleMatch = 'all' | 'any';

export interface RuleGroup {
  match: RuleMatch;
  conditions: RuleCondition[];
}

export interface RuleConditions {
  match: RuleMatch;
  groups: RuleGroup[];
}

export interface AutomationRule {
  id: string;
  name: string;
  enabled: boolean;
  trigger: RuleTrigger;
  conditions: RuleConditions;
  recipeId: Recipe['id'];
  conflictPolicy?: 'ask' | 'skip' | 'renameNew';
  catchUp?: boolean;
  allowTrash?: boolean;
  /** Why the rule stopped itself. */
  pausedReason?: string | null;
}

export interface RuleDryRun {
  files: Location[];
  preview?: RecipePreview | null;
}

export interface RuleActivity {
  ruleId: string;
  ruleName: string;
  /** RFC 3339. */
  at: string;
  files: Location[];
  operations: string[];
  outcome: 'completed' | 'failed' | 'cancelled' | 'notStarted';
  detail?: string | null;
}
