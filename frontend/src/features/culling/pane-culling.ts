import type { EntrySummary, PhotoCulling } from '../../models';
import type { CullingCommand, CullingFilter } from './culling-model';

/** What a pane needs to cull the photos of its active tab. */
export interface PaneCulling {
  readonly filter: CullingFilter;
  /** Whether the cursor moves on after a rating, flag or label. */
  readonly advance: boolean;
  cullingFor(entry: EntrySummary): PhotoCulling | undefined;
  /** The RAW files shown as part of `entry`. */
  partnersOf(entry: EntrySummary): readonly EntrySummary[];
  /** Whether `entry` is still shown once `command` is applied to it. */
  staysShown(entry: EntrySummary, command: CullingCommand): boolean;
  apply(entries: readonly EntrySummary[], command: CullingCommand): void;
  setFilter(filter: CullingFilter): void;
  setAdvance(advance: boolean): void;
  trashRejects(): void;
  compare(entries: readonly EntrySummary[]): void;
}

export const MIN_COMPARE = 2;
export const MAX_COMPARE = 4;
