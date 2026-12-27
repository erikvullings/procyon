/**
 * Resolving conflict blocks in one file: either markers already in it, or those of a three-way
 * merge of two files and their base, written into the first of them.
 */
import { errorText } from '../../i18n';
import { type Choice, type Conflict, findConflicts, resolveConflict } from './conflict-markers';
import {
  type EditableFileClient,
  type EditedFile,
  type EditSession,
  isDirty,
  type NamedLocation,
  openEditedFile,
  saveIfDirty,
} from './edit-session';
import { mergeThreeWay } from './three-way';

export interface ThreeWaySources {
  readonly base: NamedLocation;
  readonly theirs: NamedLocation;
}

export interface ConflictSession extends EditSession {
  /** The file the result is edited in and saved to. */
  readonly target: EditedFile;
  readonly name: string;
  conflicts(): readonly Conflict[];
  /** Index of the current conflict, or -1 when there is none. */
  current(): number;
  go(direction: 1 | -1): void;
  takeReveal(): number | undefined;
  resolve(choice: Choice): void;
  /** Why the other versions could not be read. */
  failure(): string | undefined;
}

export function createConflictSession(
  client: EditableFileClient,
  file: NamedLocation,
  redraw: () => void,
  threeWay?: ThreeWaySources,
): ConflictSession {
  const target = openEditedFile(client, file, redraw);
  const abort = new AbortController();
  let current = 0;
  let reveal = false;
  let failure: string | undefined;
  let others: { base: string; theirs: string } | undefined;
  let memo: { content: string; conflicts: readonly Conflict[] } | undefined;

  if (threeWay !== undefined) {
    const load = (source: NamedLocation) =>
      client.loadEditableFile({ location: source.location }, abort.signal);
    Promise.all([load(threeWay.base), load(threeWay.theirs)])
      .then(([base, theirs]) => {
        others = { base: base.content, theirs: theirs.content };
        redraw();
      })
      .catch((error: unknown) => {
        if (abort.signal.aborted) return;
        failure = errorText(error);
        redraw();
      });
  }

  // The merge replaces the text once all three versions are read; it can be undone.
  function applyMerge(): void {
    const state = target.state();
    if (threeWay === undefined || others === undefined || state.status !== 'ready') return;
    const { base, theirs } = others;
    others = undefined;
    target.controller.setContent(
      mergeThreeWay(base, state.content, theirs, { ours: file.name, theirs: threeWay.theirs.name }),
    );
    reveal = true;
  }

  const conflicts = (): readonly Conflict[] => {
    applyMerge();
    const state = target.state();
    if (state.status !== 'ready') return [];
    if (memo?.content !== state.content) {
      memo = { content: state.content, conflicts: findConflicts(state.content) };
    }
    return memo.conflicts;
  };

  const index = () => Math.min(current, conflicts().length - 1);

  return {
    target,
    name: file.name,
    conflicts,
    current: index,
    go: (direction) => {
      const count = conflicts().length;
      if (count === 0) return;
      current = (index() + direction + count) % count;
      reveal = true;
    },
    takeReveal: () => {
      if (!reveal) return undefined;
      reveal = false;
      const found = index();
      return found < 0 ? undefined : found;
    },
    resolve: (choice) => {
      const conflict = conflicts()[index()];
      const state = target.state();
      if (conflict === undefined || state.status !== 'ready') return;
      current = index();
      target.controller.setContent(resolveConflict(state.content, conflict, choice));
      reveal = true;
    },
    failure: () => failure,
    get dirty() {
      return isDirty(target);
    },
    saveAll: () => saveIfDirty(target),
    dispose: () => {
      abort.abort();
      target.controller.dispose();
    },
  };
}
