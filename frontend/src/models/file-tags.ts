import type { Location } from './location';

/** Procyon's own colour tags (task 0330); separate from macOS Finder tags. */
export type TagColor = 'red' | 'orange' | 'yellow' | 'green' | 'blue' | 'purple' | 'gray';

/** The fixed palette, in display order. */
export const TAG_COLORS: readonly TagColor[] = [
  'red',
  'orange',
  'yellow',
  'green',
  'blue',
  'purple',
  'gray',
];

/** One tagged entry. */
export interface FileTags {
  location: Location;
  colors: TagColor[];
}

export interface FileTagsRequest {
  locations: Location[];
}

/** The tagged entries among those asked for; untagged ones are omitted. */
export interface FileTagsResult {
  tags: FileTags[];
}

export interface AssignFileTagRequest {
  locations: Location[];
  color: TagColor;
  /** `true` adds the colour, `false` removes it. */
  assigned: boolean;
}

/** A palette colour with its custom name and the number of entries carrying it. */
export interface TagSummary {
  color: TagColor;
  name?: string | null;
  count: number;
}

export interface ListFileTagsResult {
  tags: TagSummary[];
}

export interface RenameFileTagRequest {
  color: TagColor;
  /** Absent or blank clears the name. */
  name?: string | null;
}

/** Most entries one tag call accepts. */
export const MAX_TAG_LOCATIONS = 5000;
