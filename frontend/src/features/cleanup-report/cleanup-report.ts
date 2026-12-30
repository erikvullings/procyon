import type { EntrySummary } from '../../models';
import { isParentEntry } from '../panes/parent-entry';

/** Rows of the "largest" and "oldest" lists (task 0308). */
export const REPORT_LIMIT = 100;

/** Names that are usually safe to clear; the person can change the list. `*` matches any run. */
export const DEFAULT_JUNK_PATTERNS: readonly string[] = [
  '.DS_Store',
  'Thumbs.db',
  'desktop.ini',
  'node_modules',
  '__pycache__',
  '.cache',
  '*.tmp',
];

export interface TypeGroup {
  /** Lower-case extension without the dot; empty for files without one. */
  readonly extension: string;
  readonly bytes: number;
  readonly entries: readonly EntrySummary[];
}

export interface CleanupReport {
  readonly byType: readonly TypeGroup[];
  readonly largest: readonly EntrySummary[];
  readonly oldest: readonly EntrySummary[];
  readonly junk: readonly EntrySummary[];
}

export function parseJunkPatterns(text: string): string[] {
  return text
    .split(/[,\n]/)
    .map((pattern) => pattern.trim())
    .filter((pattern) => pattern !== '' && pattern !== '*');
}

function matcher(patterns: readonly string[]): (name: string) => boolean {
  const expressions = patterns.map(
    (pattern) =>
      new RegExp(
        `^${pattern
          .split('*')
          .map((part) => part.replace(/[.+?^${}()|[\]\\]/g, '\\$&'))
          .join('.*')}$`,
        'i',
      ),
  );
  return (name) => expressions.some((expression) => expression.test(name));
}

const bytesOf = (entry: EntrySummary): number => entry.size ?? 0;

function extensionOf(entry: EntrySummary): string {
  const dot = entry.name.lastIndexOf('.');
  return dot > 0 ? entry.name.slice(dot + 1).toLowerCase() : '';
}

/** Groups what a folder listing already holds; nothing below its folders is read. */
export function buildCleanupReport(
  listed: readonly EntrySummary[],
  junkPatterns: readonly string[],
): CleanupReport {
  const entries = listed.filter((entry) => !isParentEntry(entry.id));
  const files = entries.filter((entry) => entry.kind === 'file');
  const types = new Map<string, EntrySummary[]>();
  for (const file of files) {
    const extension = extensionOf(file);
    const group = types.get(extension);
    if (group === undefined) types.set(extension, [file]);
    else group.push(file);
  }
  const isJunk = matcher(junkPatterns);
  return {
    byType: [...types]
      .map(([extension, group]) => ({
        extension,
        bytes: group.reduce((total, file) => total + bytesOf(file), 0),
        entries: group,
      }))
      .sort((left, right) => right.bytes - left.bytes),
    largest: [...files]
      .sort((left, right) => bytesOf(right) - bytesOf(left))
      .slice(0, REPORT_LIMIT),
    oldest: files
      .filter((file) => file.modifiedAt !== undefined)
      .sort((left, right) => Date.parse(left.modifiedAt ?? '') - Date.parse(right.modifiedAt ?? ''))
      .slice(0, REPORT_LIMIT),
    junk: entries.filter((entry) => isJunk(entry.name)),
  };
}
