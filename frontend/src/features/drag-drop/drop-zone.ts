/** Makes a row of buttons (breadcrumbs, favourites) a drop target like any other (task 0528). */

import type { VnodeDOM } from 'mithril';

import type { DropEventState, DropModifiers } from './drag-drop';
import { registerPointerFileDropTarget } from './pointer-file-drag';
import type { SpringTarget } from './spring-load';

export interface FileDropZoneTarget {
  /** A browser drag passes its event; an in-app pointer drag only the modifiers. */
  readonly onDragOver: (index: number, event: DropEventState | DropModifiers) => boolean;
  readonly onDrop: (index: number, event: DropEventState | DropModifiers) => void;
  readonly springTarget?: (index: number) => SpringTarget | undefined;
}

export function createFileDropZone(target: () => FileDropZoneTarget) {
  let unregister: (() => void) | undefined;
  let highlighted: number | undefined;
  return {
    container: {
      oncreate: ({ dom }: VnodeDOM) => {
        unregister = registerPointerFileDropTarget(dom as HTMLElement, {
          onDragOver: (index, event) =>
            index === undefined ? false : target().onDragOver(index, event),
          onDrop: (index, event) => {
            if (index !== undefined) target().onDrop(index, event);
          },
          springTarget: (index) =>
            index === undefined ? undefined : target().springTarget?.(index),
        });
      },
      onremove: () => unregister?.(),
    },
    item: (index: number) => ({
      'data-entry-index': index,
      'data-drop-target': '',
      class: highlighted === index ? 'fm-drop-target' : '',
      ondragover: (event: DragEvent) => {
        if (!target().onDragOver(index, event)) return;
        event.preventDefault();
        highlighted = index;
      },
      ondragleave: () => {
        if (highlighted === index) highlighted = undefined;
      },
      ondrop: (event: DragEvent) => {
        event.preventDefault();
        event.stopPropagation();
        highlighted = undefined;
        target().onDrop(index, event);
      },
    }),
  };
}
