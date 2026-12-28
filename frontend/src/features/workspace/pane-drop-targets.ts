/** What a drag over one pane can open and drop onto: rows, tabs, breadcrumbs (task 0528). */

import type { EntrySummary, Location, PaneId, TabId } from '../../models';
import { type DropEventState, resolveDropTarget } from '../drag-drop/drag-drop';
import type { LocationDrop } from '../drag-drop/location-drop';
import type { SpringTarget } from '../drag-drop/spring-load';
import { isParentEntry } from '../panes/parent-entry';

export interface PaneDropContext {
  readonly paneId: PaneId;
  readonly tab: { readonly id: TabId; readonly location: Location } | undefined;
  readonly tabLocation: (tabId: TabId) => Location | undefined;
  /** A tab whose listing is not loaded counts as read-only. */
  readonly tabWritable: (tabId: TabId) => boolean;
  readonly activeTabId: () => TabId | undefined;
  readonly selectTab: (tabId: TabId) => void;
  readonly navigate: (location: Location) => Promise<unknown>;
  readonly pathLocation: (path: string) => Location | undefined;
  readonly draggedLocations: () => readonly Location[];
  readonly writable: (location: Location) => boolean;
  readonly locationDrop: LocationDrop;
}

export interface PaneDropTargets {
  readonly entrySpring: (entry: EntrySummary | undefined) => SpringTarget | undefined;
  readonly tabSpring: (tabId: TabId) => SpringTarget | undefined;
  readonly locationSpring: (location: Location) => SpringTarget | undefined;
  /** The location a breadcrumb path of this pane stands for. */
  readonly pathLocation: (path: string) => Location | undefined;
  readonly over: (location: Location | undefined, event: DropEventState) => boolean;
  readonly drop: (location: Location | undefined, event: DropEventState) => void;
  readonly tabOver: (tabId: TabId, event: DropEventState) => boolean;
  readonly tabDrop: (tabId: TabId, event: DropEventState) => void;
}

function sameLocation(left: Location, right: Location): boolean {
  return left.providerId === right.providerId && left.uri === right.uri;
}

export function createPaneDropTargets(context: PaneDropContext): PaneDropTargets {
  const locationSpring = (location: Location): SpringTarget | undefined => {
    const tab = context.tab;
    if (tab === undefined || sameLocation(location, tab.location)) return undefined;
    if (context.draggedLocations().some((dragged) => sameLocation(dragged, location))) {
      return undefined;
    }
    return {
      key: `location:${context.paneId}:${location.providerId}:${location.uri}`,
      scope: `location:${context.paneId}:${tab.id}`,
      open: () => {
        void context.navigate(location);
        return async () => {
          if (context.activeTabId() !== tab.id) context.selectTab(tab.id);
          await context.navigate(tab.location);
        };
      },
    };
  };
  const writable = (location: Location | undefined): boolean =>
    location !== undefined && context.writable(location);

  return {
    locationSpring,
    entrySpring(entry) {
      if (entry === undefined || context.tab === undefined) return undefined;
      if (entry.kind !== 'directory' && !isParentEntry(entry.id)) return undefined;
      return locationSpring(resolveDropTarget(context.tab.location, entry));
    },
    tabSpring(tabId) {
      const previous = context.activeTabId();
      if (previous === undefined || previous === tabId) return undefined;
      return {
        key: `tab:${context.paneId}:${tabId}`,
        scope: `tab:${context.paneId}`,
        open: () => {
          context.selectTab(tabId);
          return () => context.selectTab(previous);
        },
      };
    },
    pathLocation: context.pathLocation,
    over: (location, event) => context.locationDrop.over(location, writable(location), event),
    drop: (location, event) => context.locationDrop.drop(location, writable(location), event),
    tabOver: (tabId, event) =>
      context.locationDrop.over(context.tabLocation(tabId), context.tabWritable(tabId), event),
    tabDrop: (tabId, event) =>
      context.locationDrop.drop(context.tabLocation(tabId), context.tabWritable(tabId), event),
  };
}
