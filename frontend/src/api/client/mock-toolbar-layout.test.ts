import { describe, expect, it } from 'vitest';
import { DEFAULT_TOOLBAR_LAYOUT, type ToolbarLayout } from '../../models/toolbar-layout';
import { MockFileManagerClient } from './mock-file-manager-client';

describe('mock toolbar layout', () => {
  it('reports no saved layout until one is saved, then returns it', async () => {
    const client = new MockFileManagerClient();
    expect(await client.getToolbarLayout()).toBeUndefined();
    const layout: ToolbarLayout = {
      version: 1,
      items: [{ kind: 'action', actionId: 'core.palette', labels: 'icon-text' }],
      sidebar: [{ kind: 'action', actionId: 'core.copy' }],
    };
    expect(await client.saveToolbarLayout(layout)).toEqual(layout);
    expect(await client.getToolbarLayout()).toEqual(layout);
  });

  it('reset forgets the saved layout so the default applies again', async () => {
    const client = new MockFileManagerClient();
    await client.saveToolbarLayout(DEFAULT_TOOLBAR_LAYOUT);
    await client.resetToolbarLayout();
    expect(await client.getToolbarLayout()).toBeUndefined();
  });
});
