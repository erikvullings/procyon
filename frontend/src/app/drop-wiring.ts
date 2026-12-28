/** The shell's one set of drop rules, and the drag helpers that go with them (task 0528). */

import { createNativeDragFeed, trackHtml5FileDrags } from '../features/drag-drop/drag-assist';
import { createLocationDrop, type LocationDrop } from '../features/drag-drop/location-drop';
import { configureSpringLoading, fileDragAssist } from '../features/drag-drop/pointer-file-drag';
import { DEFAULT_SPRING_LOAD_DELAY_MS } from '../features/drag-drop/spring-load';
import type { BrowserTransferController } from '../features/transfer/browser-transfer-controller';
import { setUi, ui } from './panels';
import { setRequest } from './requests';
import type { ShellState } from './shell-state';

/** Auto-scroll and spring-loading for drags the desktop host reports. */
export const nativeDrag = createNativeDragFeed(fileDragAssist);

export interface DropWiring {
  readonly locationDrop: LocationDrop;
  /** Starts auto-scroll and spring-loading for browser drags; returns how to stop. */
  readonly start: () => () => void;
}

export function createDropWiring(
  shellState: ShellState,
  /** `undefined` while the host cannot upload files from the person's computer. */
  browserTransfer: () => BrowserTransferController | undefined,
): DropWiring {
  return {
    locationDrop: createLocationDrop({
      platform: () => ui(shellState).platform,
      draggedLocations: () => ui(shellState).draggedLocations,
      clearDraggedLocations: () => setUi(shellState, 'draggedLocations', []),
      nativeDropInProgress: () => ui(shellState).nativeDropInProgress,
      acceptsOsFiles: (dataTransfer) => browserTransfer()?.hasOsFiles(dataTransfer) === true,
      uploadDrop: (dataTransfer, target) => {
        void browserTransfer()?.uploadDrop(dataTransfer, target);
      },
      copy: (sources, target) => void shellState.opsController.copy(sources, target),
      move: (sources, target) => void shellState.opsController.move(sources, target),
      reportError: (message) => setRequest(shellState, 'clipboardMessage', message),
      requestDroppedFile: (destination, file) =>
        shellState.dialogs.openCreateFile(destination, file),
    }),
    start() {
      configureSpringLoading(
        () => ui(shellState).currentSettings?.springLoadDelayMs ?? DEFAULT_SPRING_LOAD_DELAY_MS,
      );
      return trackHtml5FileDrags(fileDragAssist);
    },
  };
}
