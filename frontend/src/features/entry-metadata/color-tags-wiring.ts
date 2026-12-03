import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { EntrySummary } from '../../models';
import type { FileTag, TagColor } from '../../models/file-tags';
import type { ColorTagsDialogRequest } from '../dialogs/dialog-ui-controller';
import { isParentEntry } from '../panes/parent-entry';
import type { ColorTagState } from './color-tags-dialog';

type ColorTagsClient = Pick<
  WorkspaceClient,
  | 'fileTags'
  | 'assignFileTag'
  | 'listFileTags'
  | 'createFileTag'
  | 'updateFileTag'
  | 'deleteFileTag'
>;

export interface ColorTagsWiringDeps {
  client(): ColorTagsClient;
  /** The picker's current request, if it is open. */
  current(): ColorTagsDialogRequest | undefined;
  show(request: ColorTagsDialogRequest | undefined): void;
  /** Tags changed: drop cached dots and refresh the sidebar's tag list. */
  changed(): void;
  redraw(): void;
}

export interface ColorTagsWiring {
  /** Opens the manager for `entries`, showing which tags they carry. */
  open(entries: readonly EntrySummary[]): Promise<void>;
  /** Gives the tag to every selected entry, or takes it from all when they all carry it. */
  toggle(tagId: string): Promise<void>;
  create(name: string, color: TagColor): Promise<void>;
  update(tagId: string, name: string, color: TagColor): Promise<void>;
  remove(tagId: string): Promise<void>;
}

function stateOf(carrying: number, total: number): ColorTagState {
  if (carrying === 0) return 'none';
  return carrying === total ? 'all' : 'some';
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** The tag manager's behaviour (task 0330), apart from its markup. */
export function createColorTagsWiring(deps: ColorTagsWiringDeps): ColorTagsWiring {
  const loadTags = async (): Promise<readonly FileTag[]> =>
    (await deps.client().listFileTags()).tags.map((summary) => summary.tag);

  /** Runs a mutation, then reloads the tag list (and states) into the open dialog. */
  const mutate = async (action: () => Promise<unknown>): Promise<void> => {
    const request = deps.current();
    if (request === undefined) return;
    let error: string | undefined;
    try {
      await action();
    } catch (cause) {
      error = messageOf(cause);
    }
    try {
      const tags = await loadTags();
      const latest = deps.current() ?? request;
      const known = new Set(tags.map((tag) => tag.id));
      const states = Object.fromEntries(
        Object.entries(latest.states).filter(([id]) => known.has(id)),
      );
      deps.show({ ...latest, tags, states, error });
      deps.changed();
    } catch {
      // The dialog keeps its previous list.
    }
    deps.redraw();
  };

  return {
    async open(selected) {
      const entries = selected.filter((entry) => !isParentEntry(entry.id));
      if (entries.length === 0) return;
      const client = deps.client();
      const [tagged, tags] = await Promise.all([
        client.fileTags({ locations: entries.map((entry) => entry.location) }),
        loadTags().catch((): readonly FileTag[] => []),
      ]);
      const counts = new Map<string, number>();
      for (const row of tagged.tags) {
        for (const id of row.tagIds) counts.set(id, (counts.get(id) ?? 0) + 1);
      }
      const states = Object.fromEntries(
        tags.map((tag) => [tag.id, stateOf(counts.get(tag.id) ?? 0, entries.length)]),
      );
      deps.show({ entries, tags, states, error: undefined });
      deps.redraw();
    },

    async toggle(tagId) {
      const request = deps.current();
      if (request === undefined) return;
      const assigned = request.states[tagId] !== 'all';
      try {
        await deps.client().assignFileTag({
          locations: request.entries.map((entry) => entry.location),
          tagId,
          assigned,
        });
        const latest = deps.current() ?? request;
        deps.show({
          ...latest,
          states: { ...latest.states, [tagId]: assigned ? 'all' : 'none' },
          error: undefined,
        });
        deps.changed();
      } catch (cause) {
        const latest = deps.current() ?? request;
        deps.show({ ...latest, error: messageOf(cause) });
      }
      deps.redraw();
    },

    create: (name, color) => mutate(() => deps.client().createFileTag({ name, color })),
    update: (id, name, color) => mutate(() => deps.client().updateFileTag({ id, name, color })),
    remove: (id) => mutate(() => deps.client().deleteFileTag({ id })),
  };
}
