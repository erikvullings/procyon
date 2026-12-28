import m from 'mithril';
import { toast } from 'mithril-materialized';
import { CompareView } from '../features/culling/compare-view';
import { createCullingController } from '../features/culling/culling-controller';
import {
  applyCulling,
  type CullingCommand,
  matchesFilter,
} from '../features/culling/culling-model';
import { MAX_COMPARE, MIN_COMPARE, type PaneCulling } from '../features/culling/pane-culling';
import { canUseSystemTrash } from '../features/operations/system-trash';
import { resolvePreviewKind } from '../features/preview/content-preview';
import { detectImageDecodeSupport } from '../features/preview/image-decode-support';
import { readViewerImageDataUri } from '../features/preview/image-rendition';
import { errorText, t } from '../i18n';
import {
  DEFAULT_LIGHTBOX_SETTINGS,
  type EntrySummary,
  type LightboxSettings,
  type Location,
  type PaneId,
  type TabId,
} from '../models';
import { ui } from './panels';
import { tabKey } from './shell-helpers';
import type { ShellState } from './shell-state';

/** The photo shown in a pane's lightbox, as the preview wiring reports it. */
export interface ViewedPhoto {
  readonly entry: EntrySummary;
  readonly sourcePaneId: PaneId;
  readonly sourceTabId: TabId;
  readonly next: EntrySummary | undefined;
  readonly previous: EntrySummary | undefined;
}

export interface CullingWiringDeps {
  readonly viewedPhoto: (paneId: PaneId) => ViewedPhoto | undefined;
  readonly openGalleryEntry: (paneId: PaneId, entry: EntrySummary) => void;
  readonly loadAllPages: (paneId: PaneId) => Promise<void>;
  readonly updateLightboxSettings: (
    update: (lightbox: LightboxSettings) => LightboxSettings,
  ) => void;
}

/** Sets up photo culling (task 0518) for the panes, the lightbox and the compare view. */
export function createCullingWiring(state: ShellState, deps: CullingWiringDeps) {
  let comparing: { key: string; entries: readonly EntrySummary[] } | undefined;

  const controller = createCullingController({
    read: (locations) => state.client.readPhotoCulling(locations),
    start: (request) => state.client.startOperation(request),
    redraw: () => m.redraw(),
    onError: (error) => {
      toast({ html: t('culling', 'writeFailed', { reason: errorText(error) }) });
    },
  });

  function viewModeOf(key: string): string | undefined {
    const separator = key.indexOf(':');
    const pane = ui(state).workspace?.panesById[key.slice(0, separator)];
    return pane?.tabsById[key.slice(separator + 1)]?.view.viewMode;
  }

  const advance = () =>
    (ui(state).currentSettings?.lightbox ?? DEFAULT_LIGHTBOX_SETTINGS).advanceAfterRating;

  async function trashRejects(paneId: PaneId, key: string): Promise<void> {
    // Rejects beyond the pages loaded so far belong to the same folder.
    await deps.loadAllPages(paneId);
    const rejects = await controller.rejectsOf(state.directories.get(key)?.entries ?? []);
    if (rejects.length === 0) {
      toast({ html: t('culling', 'noRejects') });
      return;
    }
    const locations: readonly Location[] = rejects.map((entry) => entry.location);
    if (!canUseSystemTrash(locations)) {
      // No trash here: the permanent delete dialog always asks.
      await state.opsController.delete(locations, false, false);
      return;
    }
    // With file confirmations switched off, this bulk step is still reviewed.
    if (
      ui(state).currentSettings?.confirmFileOperations === false &&
      !(await state.dialogs.askTransferConfirm(
        t('culling', 'trashRejectsConfirm', locations.length),
      ))
    ) {
      return;
    }
    await state.opsController.trash(locations);
  }

  function compare(key: string, entries: readonly EntrySummary[]): void {
    const pictures = entries.filter((entry) => resolvePreviewKind(entry) === 'image');
    if (pictures.length < MIN_COMPARE || pictures.length > MAX_COMPARE) return;
    comparing = { key, entries: pictures };
    m.redraw();
  }

  function paneCulling(paneId: PaneId, key: string): PaneCulling {
    return {
      filter: controller.filterFor(key),
      advance: advance(),
      cullingFor: controller.cullingFor,
      partnersOf: (entry) => controller.partnersOf(key, entry),
      staysShown(entry, command) {
        if (viewModeOf(key) !== 'photos') return true;
        const current = controller.cullingFor(entry) ?? {
          location: entry.location,
          rating: 0,
          flag: 'none' as const,
          label: 'none' as const,
        };
        return matchesFilter(
          applyCulling(current, controller.changeOf([entry], command)),
          controller.filterFor(key),
        );
      },
      apply: (entries, command) => void controller.apply(key, entries, command),
      setFilter(filter) {
        // A selection must not keep photos the filter hides.
        const selection = state.selections.get(key);
        if (selection !== undefined) {
          state.selections.set(key, { ...selection, selectedEntryIds: [] });
        }
        controller.setFilter(key, filter);
      },
      setAdvance: (advanceAfterRating) =>
        deps.updateLightboxSettings((lightbox) => ({ ...lightbox, advanceAfterRating })),
      trashRejects: () => {
        trashRejects(paneId, key).catch((error: unknown) => {
          toast({ html: errorText(error) });
        });
      },
      compare: (entries) => compare(key, entries),
    };
  }

  /** Applies a culling key to the lightbox's photo; false when the pane shows none. */
  function cullViewed(viewerPaneId: PaneId, command: CullingCommand): boolean {
    const viewed = deps.viewedPhoto(viewerPaneId);
    if (viewed === undefined) return false;
    const culling = paneCulling(
      viewed.sourcePaneId,
      tabKey(viewed.sourcePaneId, viewed.sourceTabId),
    );
    const leaves = !culling.staysShown(viewed.entry, command);
    const following = viewed.next ?? (leaves ? viewed.previous : undefined);
    culling.apply([viewed.entry], command);
    if (following !== undefined && (culling.advance || leaves)) {
      deps.openGalleryEntry(viewerPaneId, following);
    }
    return true;
  }

  /** What the lightbox shows about its photo. */
  function viewedCulling(viewerPaneId: PaneId) {
    const viewed = deps.viewedPhoto(viewerPaneId);
    if (viewed === undefined) return undefined;
    const key = tabKey(viewed.sourcePaneId, viewed.sourceTabId);
    return {
      culling: controller.cullingFor(viewed.entry),
      partners: controller.partnersOf(key, viewed.entry),
    };
  }

  function compareView(): m.Children {
    const current = comparing;
    if (current === undefined) return undefined;
    return m(CompareView, {
      entries: current.entries,
      loadImage: async (entry, signal) =>
        readViewerImageDataUri(state.client, entry, await detectImageDecodeSupport(), signal),
      cullingFor: controller.cullingFor,
      partnersOf: (entry) => controller.partnersOf(current.key, entry),
      onPromote: (chosen, rest) => {
        comparing = undefined;
        void controller.apply(current.key, [chosen], { kind: 'flag', flag: 'pick' });
        void controller.apply(current.key, rest, { kind: 'flag', flag: 'reject' });
      },
      onClose: () => {
        comparing = undefined;
      },
    });
  }

  return {
    paneCulling,
    cullViewed,
    viewedCulling,
    compareView,
    isComparing: () => comparing !== undefined,
    operationSettled: controller.operationSettled,
    /** A tab's entries with pairs joined and the quick filter applied. */
    present(key: string, entries: readonly EntrySummary[]): readonly EntrySummary[] {
      const mode = viewModeOf(key);
      return controller.present(key, entries, {
        pairs: mode === 'grid' || mode === 'photos',
        filter: mode === 'photos',
      });
    },
    /** `sources` with the RAW partners the tab shows as part of them. */
    withPartners: controller.withPartnerLocations,
  };
}
