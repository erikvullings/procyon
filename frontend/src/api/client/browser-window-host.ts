import type { NativeMenuSpec } from '../../models/native-menu';
import { desktopHostRequiredError } from '../fetch-mutator';
import type { WindowChrome } from './client-types';
import type { WindowHostClient } from './window-host-client';

/**
 * The {@link WindowHostClient} of a browser page (HTTP and mock adapters): the title is the
 * document title, cosmetic desktop calls are no-ops, and the calls that have no browser
 * equivalent reject with `desktopHostRequiredError`.
 */
export class BrowserWindowHost implements WindowHostClient {
  readonly hasNativeWindow: boolean = false;

  async setWindowTitle(title: string): Promise<void> {
    document.title = title;
  }

  async setUnsavedChanges(_dirty: boolean): Promise<void> {
    // The page's `beforeunload` guard covers it.
  }

  async setWindowChrome(_chrome: WindowChrome): Promise<void> {
    // Cosmetic desktop chrome; a page has none.
  }

  async initializeNativeWindow(_options: { readonly nativeMenuBar: boolean }): Promise<void> {
    // No native title bar or menu handle to set up.
  }

  async setNativeMenu(_spec: NativeMenuSpec): Promise<void> {
    // No native menu bar.
  }

  subscribeNativeMenuActions(_onAction: (id: string) => void): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }

  async performNativeEditCommand(_command: string): Promise<void> {
    // The web view already handled the edit command.
  }

  async minimizeWindow(): Promise<void> {
    // A page cannot minimise its browser window.
  }

  async toggleMaximizeWindow(): Promise<void> {
    // A page cannot maximise its browser window.
  }

  async closeWindow(): Promise<void> {
    globalThis.close();
  }

  async startWindowDragging(): Promise<void> {
    // The browser owns the window frame.
  }

  async isWindowFullscreen(): Promise<boolean> {
    return false;
  }

  async setWindowFullscreen(_fullscreen: boolean): Promise<void> {
    // The lightbox uses the element Fullscreen API when there is no native window.
  }

  openDevtools(): Promise<void> {
    return Promise.reject(desktopHostRequiredError());
  }
}
