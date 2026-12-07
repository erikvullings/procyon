import { describe, expect, it, vi } from 'vitest';

import { MockWindowHost } from '../api/client/mock-window-host';
import type { NativeMenuDispatchContext } from '../features/native-menu/native-menu-dispatch';
import { createInitialAppState } from '../state';
import type { RuntimeKind } from '../utilities/runtime';
import { createWindowHost, type WindowHostState } from './window-host';

const WINDOWS_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)';
const MAC_UA = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)';

function setup(options: { userAgent: string; runtimeKind?: RuntimeKind }) {
  const host = new MockWindowHost();
  const state: WindowHostState = {
    appState: createInitialAppState(options.runtimeKind ?? 'tauri'),
    nativeMenuChannelReady: false,
    lastSentNativeMenuSpecJson: undefined,
    windowsNativeMenuSpec: { menus: [] },
  };
  const redraw = vi.fn();
  const shellWindow = createWindowHost({
    host,
    state,
    menuContext: () => ({}) as NativeMenuDispatchContext,
    openAbout: vi.fn(),
    redraw,
    userAgent: options.userAgent,
  });
  return { host, state, redraw, shellWindow };
}

describe('window host shell', () => {
  it('draws the in-page title bar only for the Windows desktop host', () => {
    expect(setup({ userAgent: WINDOWS_UA }).shellWindow.windowsTitlebar()).toBeDefined();
    expect(setup({ userAgent: MAC_UA }).shellWindow.windowsTitlebar()).toBeUndefined();
    expect(
      setup({ userAgent: WINDOWS_UA, runtimeKind: 'http' }).shellWindow.windowsTitlebar(),
    ).toBeUndefined();
  });

  it('subscribes to the native menu on macOS and marks the channel ready', async () => {
    const { host, state, shellWindow } = setup({ userAgent: MAC_UA });

    await shellWindow.initialize();

    expect(host.nativeWindowInitialisations).toBe(1);
    expect(state.nativeMenuChannelReady).toBe(true);
  });

  it('leaves the menu to the page on Windows: no subscription, nothing pushed to the host', async () => {
    const { host, state, shellWindow } = setup({ userAgent: WINDOWS_UA });

    await shellWindow.initialize();
    shellWindow.publishMenu({ menus: [{ title: 'File', items: [] }] });

    expect(state.nativeMenuChannelReady).toBe(false);
    expect(state.windowsNativeMenuSpec.menus).toHaveLength(1);
    expect(host.nativeMenus).toEqual([]);
  });

  it('pushes a changed menu once the channel is ready and skips an identical one', async () => {
    const { host, shellWindow } = setup({ userAgent: MAC_UA });
    await shellWindow.initialize();

    shellWindow.publishMenu({ menus: [] });
    shellWindow.publishMenu({ menus: [] });
    shellWindow.publishMenu({ menus: [{ title: 'File', items: [] }] });

    expect(host.nativeMenus).toHaveLength(2);
  });

  it('drags on a primary-button mousedown and maximises on double-click', () => {
    const { host, shellWindow } = setup({ userAgent: WINDOWS_UA });

    shellWindow.startTitlebarDrag(new MouseEvent('mousedown', { buttons: 1, detail: 1 }));
    shellWindow.startTitlebarDrag(new MouseEvent('mousedown', { buttons: 1, detail: 2 }));
    shellWindow.startTitlebarDrag(new MouseEvent('mousedown', { buttons: 2, detail: 1 }));

    expect(host.windowCalls).toEqual(['startDragging', 'toggleMaximize']);
  });
});
