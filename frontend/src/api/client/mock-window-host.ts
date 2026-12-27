import type { NativeMenuSpec } from '../../models/native-menu';
import { BrowserWindowHost } from './browser-window-host';
import type { WindowChrome } from './client-types';

/**
 * The mock adapter's window host: a browser host that also records what the shell asked of the
 * desktop window, so tests can assert on it without mocking `@tauri-apps`. It behaves like a
 * desktop host for the native menu (subscription succeeds) but has no real window.
 */
export class MockWindowHost extends BrowserWindowHost {
  readonly windowTitles: string[] = [];
  readonly windowChromes: WindowChrome[] = [];
  readonly nativeMenus: NativeMenuSpec[] = [];
  readonly nativeEditCommands: string[] = [];
  readonly windowCalls: string[] = [];
  nativeWindowInitialisations = 0;
  fullscreen = false;
  private menuListener: ((id: string) => void) | undefined;

  override async setUnsavedChanges(dirty: boolean): Promise<void> {
    this.windowCalls.push(`unsaved:${dirty}`);
  }

  override async setWindowTitle(title: string): Promise<void> {
    this.windowTitles.push(title);
    await super.setWindowTitle(title);
  }

  override async setWindowChrome(chrome: WindowChrome): Promise<void> {
    this.windowChromes.push(chrome);
  }

  override async initializeNativeWindow(): Promise<void> {
    this.nativeWindowInitialisations += 1;
  }

  override async setNativeMenu(spec: NativeMenuSpec): Promise<void> {
    this.nativeMenus.push(spec);
  }

  override async subscribeNativeMenuActions(onAction: (id: string) => void): Promise<void> {
    this.menuListener = onAction;
  }

  /** The most recent native menu spec pushed to the host. */
  get lastNativeMenu(): NativeMenuSpec | undefined {
    return this.nativeMenus.at(-1);
  }

  /** Simulates the person choosing a native menu item. */
  activateNativeMenuItem(id: string): void {
    this.menuListener?.(id);
  }

  override async performNativeEditCommand(command: string): Promise<void> {
    this.nativeEditCommands.push(command);
  }

  override async minimizeWindow(): Promise<void> {
    this.windowCalls.push('minimize');
  }

  override async toggleMaximizeWindow(): Promise<void> {
    this.windowCalls.push('toggleMaximize');
  }

  override async closeWindow(): Promise<void> {
    this.windowCalls.push('close');
  }

  override async startWindowDragging(): Promise<void> {
    this.windowCalls.push('startDragging');
  }

  override async isWindowFullscreen(): Promise<boolean> {
    return this.fullscreen;
  }

  override async setWindowFullscreen(fullscreen: boolean): Promise<void> {
    this.fullscreen = fullscreen;
  }
}
