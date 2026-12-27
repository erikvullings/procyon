import type { NativeMenuSpec } from '../../models/native-menu';
import type { WindowChrome } from './client-types';

/**
 * The host window around the page: title, theme chrome, native menu bar, window controls,
 * full screen and the developer console. Desktop-only in substance; browser hosts either no-op
 * (cosmetic calls) or reject with `desktopHostRequiredError` (calls with no browser equivalent),
 * and report `hasNativeWindow: false` so callers can fall back to a web-platform path.
 *
 * Nothing outside `api/client` and `api/events` may import `@tauri-apps/*` (enforced by
 * `import-boundaries.test.ts`): every window or native-menu call goes through this interface.
 */
export interface WindowHostClient {
  /** Whether the page runs inside a native desktop window the controls below can drive. */
  readonly hasNativeWindow: boolean;

  /** Applies theme-derived chrome colours to the host window. Cosmetic; never rejects. */
  setWindowChrome(chrome: WindowChrome): Promise<void>;

  /**
   * Tells the host whether this window holds unsaved editor text, so that closing it or quitting
   * asks first. A browser host guards with `beforeunload` instead. Never rejects.
   */
  setUnsavedChanges(dirty: boolean): Promise<void>;

  /** Sets the host window title (what the macOS Dock menu lists). Never rejects. */
  setWindowTitle(title: string): Promise<void>;

  /**
   * Removes the OS title bar and, with `nativeMenuBar`, binds the native menu handle. Desktop
   * only; resolves (never rejects) and is a no-op elsewhere.
   */
  initializeNativeWindow(options: { readonly nativeMenuBar: boolean }): Promise<void>;

  /** Replaces the native menu bar content. Never rejects (the bar is cosmetic). */
  setNativeMenu(spec: NativeMenuSpec): Promise<void>;

  /**
   * Starts delivering native menu activations (action ids) to `onAction`. Resolves once the host
   * is listening; rejects when there is no native menu to subscribe to.
   */
  subscribeNativeMenuActions(onAction: (id: string) => void): Promise<void>;

  /** Runs a native edit command (`copy`, `paste`, ...) the web view did not handle itself. */
  performNativeEditCommand(command: string): Promise<void>;

  minimizeWindow(): Promise<void>;
  toggleMaximizeWindow(): Promise<void>;
  /** Closes this window; a browser host closes the tab or window when the browser allows it. */
  closeWindow(): Promise<void>;
  /** Starts an OS window drag from a title-bar mouse-down. */
  startWindowDragging(): Promise<void>;

  /** Whether the host window is full screen. `false` when it has no window of its own. */
  isWindowFullscreen(): Promise<boolean>;
  setWindowFullscreen(fullscreen: boolean): Promise<void>;

  /** Opens the web view's developer console. Rejects where there is none. */
  openDevtools(): Promise<void>;
}
