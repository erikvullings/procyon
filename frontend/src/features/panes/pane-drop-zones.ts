/** Breadcrumbs and favourites of a pane as drop targets (task 0528). */

import type { Location } from '../../models';
import { createFileDropZone } from '../drag-drop/drop-zone';
import type { PaneDropTargets } from '../workspace/pane-drop-targets';

export interface PaneDropZonesHost {
  readonly targets: () => PaneDropTargets | undefined;
  readonly favouritesOpen: () => boolean;
  readonly openFavourites: () => void;
  readonly closeFavourites: () => void;
}

/** A zone whose items each stand for a location; `reset` before rendering them. */
function locationZone(
  host: PaneDropZonesHost,
  options: { readonly spring: boolean; readonly afterDrop?: () => void },
) {
  let locations: Location[] = [];
  const at = (index: number): Location | undefined => locations[index];
  const zone = createFileDropZone(() => ({
    onDragOver: (index, event) => host.targets()?.over(at(index), event) ?? false,
    onDrop: (index, event) => {
      host.targets()?.drop(at(index), event);
      options.afterDrop?.();
    },
    springTarget: (index) => {
      const location = at(index);
      return location === undefined || !options.spring
        ? undefined
        : host.targets()?.locationSpring(location);
    },
  }));
  return {
    container: zone.container,
    reset: (): void => {
      locations = [];
    },
    item: (location: Location | undefined) =>
      location === undefined ? {} : zone.item(locations.push(location) - 1),
  };
}

export function createPaneDropZones(host: PaneDropZonesHost) {
  /** Resting on the star opens the menu, so its favourites can be dropped onto. */
  const button = createFileDropZone(() => ({
    onDragOver: () => false,
    onDrop: () => undefined,
    springTarget: () =>
      host.favouritesOpen()
        ? undefined
        : {
            key: 'favourites',
            scope: 'favourites',
            open: () => {
              host.openFavourites();
              return () => host.closeFavourites();
            },
          },
  }));
  return {
    breadcrumbs: locationZone(host, { spring: true }),
    favourites: locationZone(host, {
      spring: false,
      afterDrop: () => host.closeFavourites(),
    }),
    favouritesButton: () => ({ ...button.container, ...button.item(0) }),
  };
}
