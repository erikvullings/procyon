import type {
  AudioTagChanges,
  AudioTagEdit,
  AudioTagField,
  AudioTagNumberField,
  AudioTags,
  AudioTagTextField,
} from '../../models';

/** Opens "Audio tags…" (task 0538). */
export const AUDIO_TAGS_ACTION_ID = 'client.audioTags';

const AUDIO_EXTENSIONS = new Set([
  'mp3',
  'flac',
  'm4a',
  'aac',
  'ogg',
  'oga',
  'opus',
  'wav',
  'wma',
  'ape',
  'wv',
  'aiff',
  'aif',
]);

export function isAudioName(name: string): boolean {
  const dot = name.lastIndexOf('.');
  return dot > 0 && AUDIO_EXTENSIONS.has(name.slice(dot + 1).toLowerCase());
}

export const TEXT_FIELDS: readonly AudioTagTextField[] = [
  'title',
  'artist',
  'albumArtist',
  'album',
  'genre',
  'composer',
  'comment',
];

export const NUMBER_FIELDS: readonly AudioTagNumberField[] = [
  'year',
  'track',
  'trackTotal',
  'disc',
  'discTotal',
];

export function fileName(tags: AudioTags): string {
  return decodeURIComponent(tags.location.uri.split('/').pop() ?? '');
}

export function sharedValue(
  files: readonly AudioTags[],
  field: AudioTagField,
): { mixed: boolean; value: string } {
  const values = new Set(files.map((file) => String(file[field] ?? '')));
  const [first = ''] = values;
  return values.size > 1 ? { mixed: true, value: '' } : { mixed: false, value: first };
}

const PATTERN_FIELDS = ['track', 'disc', 'year', 'artist', 'album', 'title'] as const;
type PatternField = (typeof PATTERN_FIELDS)[number];

const isNumberField = (field: PatternField): field is 'track' | 'disc' | 'year' =>
  field === 'track' || field === 'disc' || field === 'year';

/** Takes a file name (without extension) apart, e.g. `{track} - {artist} - {title}`. */
export function parseFileName(pattern: string, name: string): AudioTagChanges | undefined {
  const dot = name.lastIndexOf('.');
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const fields: PatternField[] = [];
  const source = pattern
    .split(/(\{[a-z]+\})/)
    .map((part) => {
      const field = PATTERN_FIELDS.find((candidate) => part === `{${candidate}}`);
      if (field === undefined) return part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      fields.push(field);
      // The last field takes the rest, so a separator may appear inside a title.
      return isNumberField(field) ? '(\\d+)' : '(.+?)';
    })
    .join('');
  if (fields.length === 0) return undefined;
  const match = new RegExp(`^${source}$`).exec(stem);
  if (match === null) return undefined;
  const changes: AudioTagChanges = {};
  for (const [index, field] of fields.entries()) {
    const value = (match[index + 1] ?? '').trim();
    if (value === '') continue;
    if (isNumberField(field)) changes[field] = Number(value);
    else changes[field] = value;
  }
  return changes;
}

export interface EditOptions {
  /** A new cover in base64; `null` removes the covers. */
  readonly cover?: string | null;
  /** Track = position in the selection, track total = count. */
  readonly numberTracks?: boolean;
  /** Tags from each file's name. */
  readonly pattern?: string;
}

/** `typed` holds only the fields the person touched; an emptied one is removed. */
export function buildEdit(
  files: readonly AudioTags[],
  typed: Partial<Record<AudioTagField, string>>,
  options: EditOptions,
): Pick<AudioTagEdit, 'common' | 'perFile'> {
  const common: AudioTagChanges = {};
  const clear: NonNullable<AudioTagChanges['clearFields']> = [];
  for (const field of TEXT_FIELDS) {
    const value = typed[field]?.trim();
    if (value === '') clear.push(field);
    else if (value !== undefined) common[field] = value;
  }
  for (const field of NUMBER_FIELDS) {
    const value = typed[field]?.trim();
    if (value === '') clear.push(field);
    else if (value !== undefined && /^\d+$/.test(value)) common[field] = Number(value);
  }
  if (options.cover === null) clear.push('cover');
  else if (options.cover !== undefined) common.coverBase64 = options.cover;
  if (options.numberTracks === true) common.trackTotal = files.length;
  if (clear.length > 0) common.clearFields = clear;

  const pattern = options.pattern?.trim() ?? '';
  if (pattern === '' && options.numberTracks !== true) return { common };
  const perFile = files.map((file, index) => ({
    ...(pattern === '' ? {} : parseFileName(pattern, fileName(file))),
    ...(options.numberTracks === true ? { track: index + 1 } : {}),
  }));
  return { common, perFile };
}

/** Whether applying the edit would change anything. */
export function hasChanges(edit: Pick<AudioTagEdit, 'common' | 'perFile'>): boolean {
  return (
    Object.keys(edit.common).length > 0 ||
    (edit.perFile?.some((changes) => Object.keys(changes).length > 0) ?? false)
  );
}
