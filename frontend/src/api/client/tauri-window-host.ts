import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

import type { WindowChrome } from './client-types';
import type { WindowHostClient } from './window-host-client';

/** The Tauri desktop implementation of {@link WindowHostClient}. */
export const tauriWindowHost: WindowHostClient = {
  hasNativeWindow: true,

  async setWindowTitle(title: string) {
    document.title = title;
    try {
      await getCurrentWindow().setTitle(title);
    } catch {
      // Not running inside a Tauri window, or the title was rejected.
    }
  },

  async setUnsavedChanges(dirty: boolean) {
    // The desktop window closes without a `beforeunload`, so the shell has to know.
    await invoke('set_unsaved_changes', { dirty }).catch(() => undefined);
  },

  async setWindowChrome(chrome: WindowChrome) {
    try {
      const win = getCurrentWindow();
      await win.setBackgroundColor(chrome.background);
      await win.setTheme(chrome.theme);
      // Windows draws its own caption, which otherwise stays at the OS chrome colour.
      await invoke('set_caption_colours', {
        background: chrome.background,
        foreground: chrome.foreground,
      });
    } catch {
      // Cosmetic only; ignore hosts that lack a window or the command.
    }
  },

  async initializeNativeWindow({ nativeMenuBar }) {
    await invoke('set_window_decorations', { decorations: false }).catch(() => undefined);
    if (nativeMenuBar) await invoke('initialize_window_handle').catch(() => undefined);
  },

  async setNativeMenu(spec) {
    // The native menu bar is cosmetic desktop chrome; a failed push shouldn't surface an error.
    await invoke('set_native_menu', { spec }).catch(() => undefined);
  },

  async subscribeNativeMenuActions(onAction) {
    // `new Channel()` synchronously reaches for `window.__TAURI_INTERNALS__` (unlike plain
    // `invoke()` calls, which are async and turn a missing host into a rejected promise), so a
    // missing host throws here and surfaces as a rejection.
    const channel = new Channel<{ id: string }>();
    channel.onmessage = (event) => onAction(event.id);
    await invoke('subscribe_native_menu_actions', { channel });
  },

  async performNativeEditCommand(command) {
    await invoke('perform_native_edit_command', { command }).catch(() => undefined);
  },

  minimizeWindow: () => getCurrentWindow().minimize(),
  toggleMaximizeWindow: () => getCurrentWindow().toggleMaximize(),
  closeWindow: () => getCurrentWindow().close(),
  startWindowDragging: () => getCurrentWindow().startDragging(),

  isWindowFullscreen: () => getCurrentWindow().isFullscreen(),
  setWindowFullscreen: (fullscreen) => getCurrentWindow().setFullscreen(fullscreen),

  openDevtools: () => invoke('open_devtools'),
};
