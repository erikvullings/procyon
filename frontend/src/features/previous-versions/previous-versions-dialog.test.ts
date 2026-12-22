import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { PreviousVersionsResult } from '../../models';
import { PreviousVersionsDialog } from './previous-versions-dialog';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const file = { providerId: 'onedrive', uri: 'onedrive://c1/report.txt' };

const history: PreviousVersionsResult = {
  versions: [
    {
      source: 'cloud',
      snapshot: '2.0',
      size: 6,
      isDirectory: false,
      location: file,
      versionId: '2.0',
      current: true,
      modifiedBy: 'Ada',
    },
    {
      source: 'cloud',
      snapshot: '1.0',
      size: 5,
      isDirectory: false,
      location: file,
      versionId: '1.0',
      current: false,
    },
  ],
};

const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
};

const click = (label: string): void => {
  [...root.querySelectorAll('button')].find((b) => b.textContent === label)?.click();
};

describe('PreviousVersionsDialog cloud history', () => {
  it('restores an earlier version and saves a copy, never offering either for the current one', async () => {
    const client = {
      previousVersions: vi.fn().mockResolvedValue(history),
      restorePreviousVersion: vi.fn().mockResolvedValue(undefined),
      savePreviousVersionCopy: vi.fn().mockResolvedValue({
        location: { providerId: 'onedrive', uri: 'onedrive://c1/r%20(v).txt' },
      }),
    };
    const onChanged = vi.fn();
    m.mount(root, {
      view: () =>
        m(PreviousVersionsDialog, {
          request: { location: file, name: 'report.txt' },
          client,
          onShow: vi.fn(),
          onChanged,
          onClose: vi.fn(),
        }),
    });
    m.redraw.sync();
    await settle();
    await settle();

    expect(root.textContent).toContain('Current version');
    expect(
      [...root.querySelectorAll('button')].filter((b) => b.textContent === 'Restore'),
    ).toHaveLength(1);

    click('Restore');
    await settle();
    expect(client.restorePreviousVersion).toHaveBeenCalledWith({
      location: file,
      versionId: '1.0',
    });
    expect(onChanged).toHaveBeenCalledOnce();
    expect(root.textContent).toContain('Restored.');

    click('Save copy');
    await settle();
    expect(client.savePreviousVersionCopy).toHaveBeenCalledWith({
      location: file,
      versionId: '1.0',
    });
    expect(root.textContent).toContain('Saved as r (v).txt.');
  });
});
