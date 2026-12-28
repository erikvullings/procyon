/** One set of rules for everything that can be dropped onto a folder (tasks 0062, 0528). */

import { t } from '../../i18n';
import type { Location, RuntimeCapabilities } from '../../models';
import { type DropEventState, operationForDrop, validateDropTarget } from './drag-drop';
import {
  type DroppedFile,
  dropFile,
  hasDroppableText,
  MAX_DROPPED_TEXT_LENGTH,
  readDroppedText,
} from './dropped-text';

export interface LocationDropHost {
  readonly platform: () => RuntimeCapabilities['platform'];
  readonly draggedLocations: () => readonly Location[];
  readonly clearDraggedLocations: () => void;
  readonly nativeDropInProgress: () => boolean;
  /** Files from the person's computer, which only a browser host can upload. */
  readonly acceptsOsFiles: (dataTransfer: DataTransfer | null | undefined) => boolean;
  readonly uploadDrop: (dataTransfer: DataTransfer, target: Location) => void;
  readonly copy: (sources: readonly Location[], target: Location) => void;
  readonly move: (sources: readonly Location[], target: Location) => void;
  readonly reportError: (message: string) => void;
  /** Asks for a name, then creates the file for dropped text or a link. */
  readonly requestDroppedFile: (destination: Location, file: DroppedFile) => void;
}

export interface LocationDrop {
  /** Whether the target accepts the drag; sets the browser's drop effect. */
  readonly over: (
    target: Location | undefined,
    writable: boolean,
    event: DropEventState,
  ) => boolean;
  readonly drop: (target: Location | undefined, writable: boolean, event: DropEventState) => void;
}

function isTextField(target: EventTarget | null | undefined): boolean {
  return (
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    (target instanceof HTMLElement && target.isContentEditable)
  );
}

export function createLocationDrop(host: LocationDropHost): LocationDrop {
  const effect = (event: DropEventState, value: DataTransfer['dropEffect']): void => {
    if (event.dataTransfer != null) event.dataTransfer.dropEffect = value;
  };

  return {
    over(target, writable, event) {
      const dataTransfer = event.dataTransfer;
      if (host.acceptsOsFiles(dataTransfer)) {
        if (target === undefined || !writable) return false;
        effect(event, 'copy');
        return true;
      }
      if (hasDroppableText(dataTransfer)) {
        if (target === undefined || !writable || isTextField(event.target)) return false;
        const allowed = dataTransfer?.effectAllowed;
        effect(event, allowed === 'link' || allowed === 'linkMove' ? 'link' : 'copy');
        return true;
      }
      if (!validateDropTarget(host.draggedLocations(), target, writable).ok) return false;
      effect(event, operationForDrop(host.platform(), event));
      return true;
    },

    drop(target, writable, event) {
      const dataTransfer = event.dataTransfer;
      if (dataTransfer != null && host.acceptsOsFiles(dataTransfer)) {
        if (target !== undefined && writable) host.uploadDrop(dataTransfer, target);
        return;
      }
      if (dataTransfer != null && hasDroppableText(dataTransfer)) {
        if (target === undefined || !writable) return;
        const dropped = readDroppedText(dataTransfer);
        if (dropped === undefined) return;
        if (dropped.kind === 'text' && dropped.text.length > MAX_DROPPED_TEXT_LENGTH) {
          host.reportError(t('clipboard', 'droppedTextTooLarge'));
          return;
        }
        host.requestDroppedFile(target, dropFile(dropped, host.platform(), event.altKey));
        return;
      }
      const sources = host.draggedLocations();
      const validation = validateDropTarget(sources, target, writable);
      if (!validation.ok) {
        if (!validation.noOp) host.reportError(validation.message);
        return;
      }
      if (target === undefined) return;
      host.clearDraggedLocations();
      if (host.nativeDropInProgress() || operationForDrop(host.platform(), event) === 'copy') {
        host.copy(sources, target);
      } else {
        host.move(sources, target);
      }
    },
  };
}
