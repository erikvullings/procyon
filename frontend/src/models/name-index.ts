import type { Location } from './location';

export type NameIndexState = 'building' | 'ready' | 'failed';

export interface NameIndexFolder {
  readonly location: Location;
  readonly state: NameIndexState;
  readonly problem?: string | null | undefined;
  readonly entries: number;
  readonly bytes: number;
}

export interface NameIndex {
  readonly folders: readonly NameIndexFolder[];
  readonly excluded: readonly string[];
  readonly alwaysExcluded: readonly string[];
}

export interface NameIndexChoice {
  readonly folders: readonly Location[];
  readonly excluded: readonly string[];
}
