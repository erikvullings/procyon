import { describe, expect, it } from 'vitest';

import { HttpFileManagerClient } from './http-file-manager-client';
import { MockFileManagerClient } from './mock-file-manager-client';

describe('MockWindowHost', () => {
  it('records native menu pushes and delivers menu activations to the subscriber', async () => {
    const { windowHost } = new MockFileManagerClient();
    const received: string[] = [];

    await windowHost.subscribeNativeMenuActions((id) => received.push(id));
    await windowHost.setNativeMenu({ menus: [] });
    windowHost.activateNativeMenuItem('core.copyPath');

    expect(received).toEqual(['core.copyPath']);
    expect(windowHost.lastNativeMenu).toEqual({ menus: [] });
  });

  it('keeps full screen state in memory', async () => {
    const { windowHost } = new MockFileManagerClient();

    await windowHost.setWindowFullscreen(true);

    await expect(windowHost.isWindowFullscreen()).resolves.toBe(true);
  });
});

describe('MockTerminalClient', () => {
  it('echoes written bytes and reports the exit on close', async () => {
    const { terminal } = new MockFileManagerClient();
    const events: unknown[] = [];

    const id = await terminal.open(
      { providerId: 'local', uri: 'file:///home' },
      80,
      24,
      (event) => events.push(event),
      false,
    );
    await terminal.write(id, new Uint8Array([104, 105]));
    await expect(terminal.close(id)).resolves.toBe(true);

    expect(events).toEqual([{ type: 'output', data: [104, 105] }, { type: 'exited' }]);
  });
});

describe('browser window host', () => {
  it('fails explicitly for desktop-only window calls', async () => {
    const { windowHost } = new HttpFileManagerClient();

    await expect(windowHost.subscribeNativeMenuActions(() => undefined)).rejects.toMatchObject({
      code: 'desktopHostRequired',
    });
    await expect(windowHost.setWindowFullscreen(true)).resolves.toBeUndefined();
    await expect(windowHost.isWindowFullscreen()).resolves.toBe(false);
  });
});
