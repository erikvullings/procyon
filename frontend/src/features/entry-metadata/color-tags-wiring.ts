import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { EntrySummary } from '../../models';
import { TAG_COLORS, type TagColor } from '../../models/file-tags';
import type { ColorTagsDialogRequest } from '../dialogs/dialog-ui-controller';
import { isParentEntry } from '../panes/parent-entry';
import type { ColorTagState } from './color-tags-dialog';

type ColorTagsClient = Pick<WorkspaceClient, 'fileTags' | 'assignFileTag' | 'listFileTags'>;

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
  /** Opens the picker for `entries`, showing which colours they carry. */
  open(entries: readonly EntrySummary[]): Promise<void>;
  /** Gives `color` to every selected entry, or takes it from all when they all carry it. */
  toggle(color: TagColor): Promise<void>;
}

function stateOf(carrying: number, total: number): ColorTagState {
  if (carrying === 0) return 'none';
  return carrying === total ? 'all' : 'some';
}

/** The colour-tag picker's behaviour (task 0330), apart from its markup. */
export function createColorTagsWiring(deps: ColorTagsWiringDeps): ColorTagsWiring {
  return {
    async open(selected) {
      const entries = selected.filter((entry) => !isParentEntry(entry.id));
      if (entries.length === 0) return;
      const client = deps.client();
      const locations = entries.map((entry) => entry.location);
      const [tagged, summary] = await Promise.all([
        client.fileTags({ locations }),
        client.listFileTags().catch(() => ({ tags: [] })),
      ]);
      const counts = new Map<TagColor, number>();
      for (const row of tagged.tags) {
        for (const color of row.colors) counts.set(color, (counts.get(color) ?? 0) + 1);
      }
      const states = Object.fromEntries(
        TAG_COLORS.map((color) => [color, stateOf(counts.get(color) ?? 0, entries.length)]),
      ) as Record<TagColor, ColorTagState>;
      const names: Partial<Record<TagColor, string>> = {};
      for (const row of summary.tags) {
        if (row.name) names[row.color] = row.name;
      }
      deps.show({ entries, states, names });
      deps.redraw();
    },

    async toggle(color) {
      const request = deps.current();
      if (request === undefined) return;
      const assigned = request.states[color] !== 'all';
      await deps
        .client()
        .assignFileTag({
          locations: request.entries.map((entry) => entry.location),
          color,
          assigned,
        })
        .then(() => {
          const latest = deps.current() ?? request;
          deps.show({
            ...latest,
            states: { ...latest.states, [color]: assigned ? 'all' : 'none' },
          });
          deps.changed();
        })
        .catch(() => undefined);
      deps.redraw();
    },
  };
}
