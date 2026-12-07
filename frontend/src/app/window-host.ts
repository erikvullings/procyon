import m, { type Vnode } from 'mithril';

import type { WindowHostClient } from '../api/client/window-host-client';
import type { NativeMenuDispatchContext } from '../features/native-menu/native-menu-dispatch';
import { dispatchNativeMenuAction } from '../features/native-menu/native-menu-dispatch';
import { WindowsNativeMenu } from '../features/native-menu/windows-native-menu';
import { t } from '../i18n';
import type { NativeMenuSpec } from '../models';
import { ui } from './panels';
import { windowControlIcon } from './shell-helpers';
import type { ShellState } from './shell-state';

/** What the shell's window chrome reads and updates (the native-menu sync bookkeeping). */
export type WindowHostState = Pick<
  ShellState,
  'appState' | 'nativeMenuChannelReady' | 'lastSentNativeMenuSpecJson' | 'windowsNativeMenuSpec'
>;

export interface WindowHostDeps {
  readonly host: WindowHostClient;
  readonly state: WindowHostState;
  /** Where native-menu activations go (the shell's menu dispatcher). */
  readonly menuContext: () => NativeMenuDispatchContext;
  readonly openAbout: () => void;
  readonly redraw: () => void;
  readonly userAgent?: string;
}

export interface WindowHostShell {
  /** Windows draws its own title bar and menu inside the page; other hosts use native ones. */
  isWindowsTauriHost(): boolean;
  /** Primary-button mousedown on a title bar: drag the window, or maximise on double-click. */
  startTitlebarDrag(event: MouseEvent): void;
  /** Sets the window up for a desktop runtime and starts listening to native menu activations. */
  initialize(): Promise<void>;
  /**
   * Hands a freshly built menu to the host. On Windows the page draws the menu itself, so only the
   * spec is kept; elsewhere an unchanged spec is not sent again.
   */
  publishMenu(spec: NativeMenuSpec): void;
  /** The in-page Windows title bar with its menu and window controls; `undefined` elsewhere. */
  windowsTitlebar(): Vnode | undefined;
}

/**
 * The shell's window chrome over the `WindowHostClient` (task 0417): title bar drag, the Windows
 * in-page title bar, and keeping the native menu bar in step. The Tauri calls themselves live in
 * the client adapter (task 0414).
 */
export function createWindowHost(deps: WindowHostDeps): WindowHostShell {
  const { host, state } = deps;
  const userAgent = deps.userAgent ?? navigator.userAgent;

  const isWindowsTauriHost = (): boolean =>
    ui(state).runtimeKind === 'tauri' && /Windows/i.test(userAgent);

  /**
   * Manual drag start (Tauri's "Manual Implementation of data-tauri-drag-region" pattern) instead of
   * the declarative attribute: the declarative form left WebView2's mouse/pointer capture in a bad
   * state after a drag, so titlebar menu clicks stopped registering until a second click. Starting
   * the OS drag ourselves on primary-button mousedown (and toggling maximize on double-click,
   * standard titlebar UX) avoids that stuck capture.
   */
  function startTitlebarDrag(event: MouseEvent): void {
    if (event.buttons !== 1) return;
    event.preventDefault();
    if (event.detail === 2) {
      void host.toggleMaximizeWindow();
      return;
    }
    void host.startWindowDragging();
  }

  async function initialize(): Promise<void> {
    const nativeMenuBar = !isWindowsTauriHost();
    try {
      await host.initializeNativeWindow({ nativeMenuBar });
      if (!nativeMenuBar) return;
      await host.subscribeNativeMenuActions((id) => {
        dispatchNativeMenuAction(deps.menuContext(), id);
        deps.redraw();
      });
      state.nativeMenuChannelReady = true;
      deps.redraw();
    } catch {
      // No native menu to subscribe to (a test mount, or a host without one): the bar is cosmetic.
    }
  }

  function publishMenu(spec: NativeMenuSpec): void {
    state.windowsNativeMenuSpec = spec;
    if (isWindowsTauriHost() || !state.nativeMenuChannelReady) return;
    const serialized = JSON.stringify(spec);
    if (serialized === state.lastSentNativeMenuSpecJson) return;
    state.lastSentNativeMenuSpecJson = serialized;
    void host.setNativeMenu(spec);
  }

  function windowsTitlebar(): Vnode | undefined {
    if (!isWindowsTauriHost()) return undefined;
    return m('.fm-windows-titlebar', [
      m('span.fm-windows-titlebar-label', { onmousedown: startTitlebarDrag }, [
        m('img.fm-windows-titlebar-icon', {
          src: '/favicon-96x96.png',
          alt: '',
          'aria-hidden': 'true',
        }),
        t('shell', 'title'),
      ]),
      m(WindowsNativeMenu, {
        spec: state.windowsNativeMenuSpec,
        onAction: (id: string) => dispatchNativeMenuAction(deps.menuContext(), id),
        onRole: (role: string) => {
          if (role === 'minimize') void host.minimizeWindow();
          if (role === 'zoom') void host.toggleMaximizeWindow();
          if (role === 'quit') void host.closeWindow();
          if (role === 'about') {
            deps.openAbout();
            deps.redraw();
          }
        },
      }),
      // Fills the flex gap left by the menu bar's natural width so most of the bar is draggable,
      // without tagging the whole titlebar - which would make the menu's absolutely-positioned
      // dropdown popups (its DOM descendants) draggable too and swallow clicks on their items into
      // a window-drag gesture instead.
      m('.fm-windows-titlebar-spacer', { onmousedown: startTitlebarDrag }),
      m('.fm-windows-titlebar-controls', [
        m(
          'button',
          {
            type: 'button',
            'aria-label': t('shell', 'minimize'),
            onclick: () => void host.minimizeWindow(),
          },
          windowControlIcon('M1 6.5h10'),
        ),
        m(
          'button',
          {
            type: 'button',
            'aria-label': t('shell', 'maximize'),
            onclick: () => void host.toggleMaximizeWindow(),
          },
          windowControlIcon('M1.5 1.5h9v9h-9z'),
        ),
        m(
          'button.fm-windows-titlebar-close',
          {
            type: 'button',
            'aria-label': t('button', 'close'),
            onclick: () => void host.closeWindow(),
          },
          windowControlIcon('M1.5 1.5l9 9M10.5 1.5l-9 9'),
        ),
      ]),
    ]);
  }

  return {
    isWindowsTauriHost,
    startTitlebarDrag,
    initialize,
    publishMenu,
    windowsTitlebar,
  };
}
