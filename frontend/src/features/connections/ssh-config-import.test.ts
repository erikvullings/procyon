import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { SshConfigPreview } from '../../models/connection';
import { SshConfigImport } from './ssh-config-import';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const preview: SshConfigPreview = {
  source: '/home/me/.ssh/config',
  found: true,
  hosts: [
    {
      alias: 'bastion',
      host: 'bastion.example.org',
      port: 22,
      user: 'ops',
      jumpUnresolved: false,
    },
    {
      alias: 'inner',
      host: '10.0.0.5',
      port: 2200,
      user: 'deploy',
      jump: 'bastion',
      jumpUnresolved: false,
      existingConnectionId: '11111111-1111-4111-8111-111111111111',
    },
  ],
};

const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
};

const click = (label: string): void => {
  [...root.querySelectorAll('button')].find((b) => b.textContent?.includes(label))?.click();
};

describe('SshConfigImport', () => {
  it('previews the hosts, imports the ticked ones and reports the outcome', async () => {
    const onImport = vi.fn().mockResolvedValue({ created: 1, updated: 0, missing: [] });
    const onImported = vi.fn();
    m.mount(root, {
      view: () =>
        m(SshConfigImport, {
          onPreview: () => Promise.resolve(preview),
          onImport,
          onImported,
        }),
    });
    m.redraw.sync();

    click('Import from ~/.ssh/config');
    await settle();
    expect(root.textContent).toContain('/home/me/.ssh/config');
    expect(root.textContent).toContain('ops@bastion.example.org:22');
    expect(root.textContent).toContain('via bastion');
    expect(root.textContent).toContain('updates the saved connection');

    // Untick the second host, then import: only the first goes.
    const rows = root.querySelectorAll<HTMLElement>('.fm-tick-row');
    rows[1]?.click();
    m.redraw.sync();
    click('Import 1');
    await settle();

    expect(onImport).toHaveBeenCalledWith(['bastion']);
    expect(onImported).toHaveBeenCalledOnce();
    expect(root.textContent).toContain('Imported: 1 new, 0 updated.');
  });

  it('says so when the file is missing', async () => {
    m.mount(root, {
      view: () =>
        m(SshConfigImport, {
          onPreview: () => Promise.resolve({ source: '/x', found: false, hosts: [] }),
          onImport: vi.fn(),
          onImported: vi.fn(),
        }),
    });
    m.redraw.sync();
    click('Import from ~/.ssh/config');
    await settle();
    expect(root.textContent).toContain('not found');
  });
});
