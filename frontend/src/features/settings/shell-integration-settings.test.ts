import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConnectionClient } from '../../api/client/connection-client';
import type { ShellIntegrationStatus } from '../../models';
import { ShellIntegrationSettings } from './shell-integration-settings';

describe('ShellIntegrationSettings', () => {
  let root: HTMLElement;

  beforeEach(() => {
    root = document.createElement('div');
    document.body.appendChild(root);
  });

  afterEach(() => {
    m.mount(root, null);
    root.remove();
  });

  async function mountWith(client: Partial<ConnectionClient>) {
    m.mount(root, {
      view: () => m(ShellIntegrationSettings, { client: client as ConnectionClient }),
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();
  }

  const checkboxes = () => [...root.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];

  it('shows nothing where the host offers no integrations', async () => {
    await mountWith({ getShellIntegrations: vi.fn().mockResolvedValue([]) });

    expect(root.textContent).toBe('');
  });

  it('switches an integration on and shows what the host then reports', async () => {
    const off: ShellIntegrationStatus[] = [{ integration: 'commandLine', installed: false }];
    const setShellIntegration = vi
      .fn()
      .mockResolvedValue([{ integration: 'commandLine', installed: true }]);
    await mountWith({
      getShellIntegrations: vi.fn().mockResolvedValue(off),
      setShellIntegration,
    });

    checkboxes()[0]?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();

    expect(setShellIntegration).toHaveBeenCalledWith('commandLine', true);
    expect(checkboxes()[0]?.checked).toBe(true);
  });

  it('reports a failure and leaves the switch off', async () => {
    await mountWith({
      getShellIntegrations: vi.fn().mockResolvedValue([{ integration: 'links', installed: false }]),
      setShellIntegration: vi.fn().mockRejectedValue(new Error('access denied')),
    });

    checkboxes()[0]?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();

    expect(root.querySelector('[role="alert"]')?.textContent).toContain('access denied');
    expect(checkboxes()[0]?.checked).toBe(false);
  });
});
