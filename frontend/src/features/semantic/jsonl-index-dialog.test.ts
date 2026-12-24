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
    const facetOf = (key: string): string =>
      (root.querySelector(`select[aria-label="Facet: ${key}"]`) as HTMLSelectElement).value;
    expect(facetOf('pub_date')).toBe('date');
    expect(facetOf('channel.title')).toBe('category');
    expect(facetOf('url')).toBe('text');

    // Keep one more key for display while also using it as a numeric facet.
    const views = root.querySelector('select[aria-label$=": viewsCount"]') as HTMLSelectElement;
    views.value = 'keep';
    views.dispatchEvent(new Event('change'));
    const facet = root.querySelector('select[aria-label="Facet: viewsCount"]') as HTMLSelectElement;
    facet.value = 'number';
    facet.dispatchEvent(new Event('change'));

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
          keep: ['viewsCount'],
          facets: [['viewsCount', 'number']],
        }),
      }),
    );
    expect(confirm).toHaveBeenCalledOnce();
  });

  it('round-trips legacy standard-role and searchable overlaps through enrolment', async () => {
    const client = new MockFileManagerClient();
    const request = await requestFor(client);
    const inspection = await client.inspectSemanticJsonlFile(request);
    const suggestedMapping = {
      title: 'title',
      body: ['text'],
      source: 'text',
      reference: 'text',
      date: 'text',
      extra: [],
      keep: ['text'],
    };
    vi.spyOn(client, 'inspectSemanticJsonlFile').mockResolvedValue({
      ...inspection,
      suggestedMapping,
    });
    const preview = vi.spyOn(client, 'previewSemanticEnrolment');
    const { onAdded } = mountDialog(client, request);
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));

    const add = [...root.querySelectorAll('button')].find((button) =>
      button.textContent?.includes('Add to index'),
    ) as HTMLButtonElement;
    expect(add.disabled).toBe(false);
    add.click();
    await vi.waitFor(() => expect(preview).toHaveBeenCalledOnce());
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({
        jsonlMapping: expect.objectContaining({
          title: 'title',
          body: ['text'],
          source: 'text',
          reference: 'text',
          date: 'text',
          extra: [],
          keep: ['text'],
        }),
      }),
    );
    await vi.waitFor(() => expect(onAdded).toHaveBeenCalledOnce());
  });

  it('keeps unrelated legacy roles when a key is edited before enrolment', async () => {
    const client = new MockFileManagerClient();
    const request = await requestFor(client);
    const inspection = await client.inspectSemanticJsonlFile(request);
    vi.spyOn(client, 'inspectSemanticJsonlFile').mockResolvedValue({
      ...inspection,
      suggestedMapping: {
        title: 'text',
        body: ['text'],
        source: 'text',
        reference: 'text',
        date: 'text',
        extra: [],
        keep: ['text'],
      },
    });
    const preview = vi.spyOn(client, 'previewSemanticEnrolment');
    mountDialog(client, request);
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));

    const role = root.querySelector('select[aria-label$=": text"]') as HTMLSelectElement;
    const selected = new Set([...role.selectedOptions].map((option) => option.value));
    selected.add('extra');
    for (const option of [...role.options]) option.selected = selected.has(option.value);
    role.dispatchEvent(new Event('change'));

    const add = [...root.querySelectorAll('button')].find((button) =>
      button.textContent?.includes('Add to index'),
    ) as HTMLButtonElement;
    add.click();
    await vi.waitFor(() => expect(preview).toHaveBeenCalledOnce());
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({
        jsonlMapping: expect.objectContaining({
          title: 'text',
          body: ['text'],
          source: 'text',
          reference: 'text',
          date: 'text',
          extra: ['text'],
          keep: ['text'],
        }),
      }),
    );
  });

  it('does not offer No facet for automatic date, source, or reference roles', async () => {
    const client = new MockFileManagerClient();
    mountDialog(client, await requestFor(client));
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));
    for (const key of ['pub_date', 'channel.title', 'url']) {
      const facet = root.querySelector(`select[aria-label="Facet: ${key}"]`) as HTMLSelectElement;
      expect([...facet.options].some((option) => option.value === 'none')).toBe(false);
    }
  });

  it('shows multiple automatic facets for overlapping source, reference and date roles', async () => {
    const client = new MockFileManagerClient();
    const request = await requestFor(client);
    const inspection = await client.inspectSemanticJsonlFile(request);
    vi.spyOn(client, 'inspectSemanticJsonlFile').mockResolvedValue({
      ...inspection,
      suggestedMapping: {
        title: 'title',
        body: ['text'],
        source: 'text',
        reference: 'text',
        date: 'text',
      },
    });
    mountDialog(client, request);
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));

    const facet = root.querySelector('select[aria-label="Facet: text"]') as HTMLSelectElement;
    expect(facet.value).toBe('multiple');
    expect([...facet.options].some((option) => option.value === 'none')).toBe(false);
    expect(facet.textContent).toContain('Multiple automatic facets');
  });

  it('shows a mapping error and blocks preview for a body facet conflict', async () => {
    const client = new MockFileManagerClient();
    const preview = vi.spyOn(client, 'previewSemanticEnrolment');
    mountDialog(client, await requestFor(client));
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));
    const role = root.querySelector('select[aria-label$=": viewsCount"]') as HTMLSelectElement;
    role.value = 'body';
    role.dispatchEvent(new Event('change'));
    const facet = root.querySelector('select[aria-label="Facet: viewsCount"]') as HTMLSelectElement;
    facet.value = 'number';
    facet.dispatchEvent(new Event('change'));
    m.redraw.sync();
    const add = [...root.querySelectorAll('button')].find((button) =>
      button.textContent?.includes('Add to index'),
    ) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    expect(root.textContent).toContain('title, body or extra');
    expect(preview).not.toHaveBeenCalled();
  });

  it('shows a mapping error and blocks preview for a facet key with ASCII controls', async () => {
    const client = new MockFileManagerClient();
    const request = await requestFor(client);
    const inspection = await client.inspectSemanticJsonlFile(request);
    const sample = inspection.keys[0];
    if (sample === undefined) throw new Error('no sampled key');
    const badKey = 'bad\nkey';
    vi.spyOn(client, 'inspectSemanticJsonlFile').mockResolvedValue({
      ...inspection,
      keys: [...inspection.keys, { ...sample, key: badKey, sample: 'value' }],
    });
    const preview = vi.spyOn(client, 'previewSemanticEnrolment');
    mountDialog(client, request);
    await vi.waitFor(() => expect(root.querySelectorAll('tbody tr').length).toBeGreaterThan(3));
    const facet = [...root.querySelectorAll('select')].find(
      (select) => select.getAttribute('aria-label') === `Facet: ${badKey}`,
    ) as HTMLSelectElement;
    facet.value = 'number';
    facet.dispatchEvent(new Event('change'));
    m.redraw.sync();
    const add = [...root.querySelectorAll('button')].find((button) =>
      button.textContent?.includes('Add to index'),
    ) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    expect(root.textContent).toContain('control character');
    expect(preview).not.toHaveBeenCalled();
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
