import type { Location } from './location';

/** The fixed palette a tag picks its colour from (task 0330). */
export type TagColor =
  | 'red'
  | 'orange'
  | 'yellow'
  | 'green'
  | 'blue'
  | 'purple'
  | 'pink'
  | 'teal'
  | 'brown'
  | 'indigo'
  | 'gray';

/** The palette, in display order. */
export const TAG_COLORS: readonly TagColor[] = [
  'red',
  'orange',
  'yellow',
  'green',
  'blue',
  'purple',
  'pink',
  'teal',
  'brown',
  'indigo',
  'gray',
];

/** A tag the person created: Procyon's own, separate from macOS Finder tags. */
export interface FileTag {
  id: string;
  name: string;
  color: TagColor;
}

/** A tag and how many entries carry it. */
export interface TagSummary {
  tag: FileTag;
  count: number;
}

/** One tagged entry. */
export interface FileTags {
  location: Location;
  tagIds: string[];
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
  tagId: string;
  /** `true` adds the tag, `false` removes it. */
  assigned: boolean;
}

export interface ListFileTagsResult {
  tags: TagSummary[];
}

export interface CreateFileTagRequest {
  name: string;
  color: TagColor;
}

export interface UpdateFileTagRequest {
  id: string;
  name?: string;
  color?: TagColor;
}

export interface DeleteFileTagRequest {
  id: string;
}

/** Most entries one tag call accepts. */
export const MAX_TAG_LOCATIONS = 5000;
