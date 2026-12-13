import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import { JsonlIndexDialog, type JsonlIndexRequest } from './jsonl-index-dialog';

let root: HTMLElement;

/** A request for a file listed in the mock workspace's active folder. */
async function requestFor(client: MockFileManagerClient): Promise<JsonlIndexRequest> {
  const workspace = await client.startWorkspace();
  const pane = workspace.panesById[workspace.activePaneId];
  const folder = pane?.tabsById[pane.activeTabId]?.location;
  if (folder === undefined) throw new Error('no active folder');
  return {
    workspaceId: workspace.id,
    location: {
      providerId: folder.providerId,
      uri: `${folder.uri.replace(/\/$/, '')}/videos.jsonl`,
    },
    name: 'videos.jsonl',
  };
}

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function mountDialog(
  client: MockFileManagerClient,
  request: JsonlIndexRequest,
  onAdded = vi.fn(),
  onCancel = vi.fn(),
) {
  m.mount(root, {
    view: () => m(JsonlIndexDialog, { request, client, onAdded, onCancel }),
  });
  return { onAdded, onCancel };
}

describe('JsonlIndexDialog', () => {
  it('lists the keys with the suggested roles preselected and enrols the single file with them', async () => {
    const client = new MockFileManagerClient();
    const inspect = vi.spyOn(client, 'inspectSemanticJsonlFile');
    const preview = vi.spyOn(client, 'previewSemanticEnrolment');
    const confirm = vi.spyOn(client, 'confirmSemanticEnrolment');
    const request = await requestFor(client);
    const { onAdded } = mountDialog(client, request);
    await vi.waitFor(() => expect(inspect).toHaveBeenCalledOnce());
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));

    const roleOf = (key: string): string =>
      (root.querySelector(`select[aria-label$=": ${key}"]`) as HTMLSelectElement).value;
    expect(roleOf('title')).toBe('title');
    expect(roleOf('text')).toBe('body');
    expect(roleOf('channel.title')).toBe('source');
    expect(roleOf('url')).toBe('reference');
    expect(roleOf('viewsCount')).toBe('none');

    // Keep one more key as an extra field.
    const views = root.querySelector('select[aria-label$=": viewsCount"]') as HTMLSelectElement;
    views.value = 'extra';
    views.dispatchEvent(new Event('change'));

    const add = [...root.querySelectorAll('button')].find((button) =>
      button.textContent?.includes('Add to index'),
    ) as HTMLButtonElement;
    expect(add.disabled).toBe(false);
    add.click();
    await vi.waitFor(() => expect(onAdded).toHaveBeenCalledOnce());
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({
        recursive: false,
        location: request.location,
        jsonlMapping: expect.objectContaining({
          title: 'title',
          body: ['text'],
          source: 'channel.title',
          reference: 'url',
          date: 'pub_date',
          extra: ['viewsCount'],
        }),
      }),
    );
    expect(confirm).toHaveBeenCalledOnce();
  });

  it('blocks adding while neither a title nor a body key is chosen', async () => {
    const client = new MockFileManagerClient();
    mountDialog(client, await requestFor(client));
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));
    for (const key of ['title', 'text']) {
      const select = root.querySelector(`select[aria-label$=": ${key}"]`) as HTMLSelectElement;
      select.value = 'none';
      select.dispatchEvent(new Event('change'));
    }
    m.redraw.sync();
    const add = [...root.querySelectorAll('button')].find((button) =>
      button.textContent?.includes('Add to index'),
    ) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    expect(root.textContent).toContain('Choose a title or at least one body key.');
  });
});
