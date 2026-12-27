/** Merge conflict blocks as version control writes them, and choosing a side of one. */
export interface Conflict {
  /** Line of the `<<<<<<<` marker. */
  readonly start: number;
  /** Line after the `>>>>>>>` marker. */
  readonly end: number;
  readonly ours: readonly string[];
  readonly theirs: readonly string[];
  /** Present in the `diff3` conflict style. */
  readonly base?: readonly string[];
  readonly oursName: string;
  readonly theirsName: string;
}

export type Choice = 'ours' | 'theirs' | 'both';

const OURS = '<<<<<<<';
const BASE = '|||||||';
const SPLIT = '=======';
const THEIRS = '>>>>>>>';

function marker(line: string, mark: string): boolean {
  return line === mark || line.startsWith(`${mark} `);
}

/** Every complete conflict in `text`; an unterminated block is ordinary text. */
export function findConflicts(text: string): readonly Conflict[] {
  const lines = text.split('\n');
  const found: Conflict[] = [];
  let open:
    | { start: number; name: string; ours: string[]; base?: string[]; theirs?: string[] }
    | undefined;
  lines.forEach((line, index) => {
    if (marker(line, OURS)) {
      open = { start: index, name: line.slice(OURS.length + 1), ours: [] };
    } else if (open === undefined) {
      return;
    } else if (marker(line, BASE) && open.theirs === undefined) {
      open.base = [];
    } else if (line === SPLIT && open.theirs === undefined) {
      open.theirs = [];
    } else if (marker(line, THEIRS) && open.theirs !== undefined) {
      found.push({
        start: open.start,
        end: index + 1,
        ours: open.ours,
        theirs: open.theirs,
        ...(open.base === undefined ? {} : { base: open.base }),
        oursName: open.name,
        theirsName: line.slice(THEIRS.length + 1),
      });
      open = undefined;
    } else {
      (open.theirs ?? open.base ?? open.ours).push(line);
    }
  });
  return found;
}

/** `text` with one conflict block replaced by the chosen lines. */
export function resolveConflict(text: string, conflict: Conflict, choice: Choice): string {
  const lines = text.split('\n');
  const chosen =
    choice === 'ours'
      ? conflict.ours
      : choice === 'theirs'
        ? conflict.theirs
        : [...conflict.ours, ...conflict.theirs];
  lines.splice(conflict.start, conflict.end - conflict.start, ...chosen);
  return lines.join('\n');
}

export function conflictBlock(
  ours: readonly string[],
  theirs: readonly string[],
  names: { readonly ours: string; readonly theirs: string },
): readonly string[] {
  return [`${OURS} ${names.ours}`, ...ours, SPLIT, ...theirs, `${THEIRS} ${names.theirs}`];
}
