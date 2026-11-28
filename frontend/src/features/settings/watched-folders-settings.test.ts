import m from 'mithril';
import { afterEach, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { toCommandError } from '../../api/client/tauri-command-error';
import { setLocale } from '../../i18n';
import type { Location } from '../../models/location';
import { WatchedFoldersSettings } from './watched-folders-settings';

const root = document.createElement('div');

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function click(text: string) {
  const button = [...root.querySelectorAll('button')].find((item) => item.textContent === text);
  expect(button).toBeDefined();
  button?.click();
  m.redraw.sync();
}

it('adds multiple folders with independent settings and removes one', async () => {
  const client = new MockFileManagerClient();
  const location: Location = { providerId: 'local', uri: 'file:///Downloads' };
  document.body.append(root);
  setLocale('en');
  m.mount(root, {
    view: () =>
      m(WatchedFoldersSettings, {
        client,
        paneFolders: { left: { providerId: 'local', uri: 'file:///Documents' }, right: location },
      }),
  });
  await vi.waitFor(() => expect(root.querySelector('button')?.disabled).toBe(false));
  expect(root.textContent).toContain('Left: Documents');
  click('Right: Downloads');
  const delay = root.querySelector<HTMLInputElement>('input[type=number]');
  expect(delay?.value).toBe('48');
  if (delay) {
    delay.value = '24';
    delay.dispatchEvent(new Event('input', { bubbles: true }));
  }
  root.querySelector<HTMLInputElement>('input[type=checkbox]')?.click();
  click('Enable automatic filing');
  await vi.waitFor(async () => {
    const { folders } = await client.manageWatchedFolders({ action: 'list' });
    expect(folders[0]).toMatchObject({ root: location, delayHours: 24, paused: true });
  });
  await vi.waitFor(() => expect(root.querySelector('button')?.disabled).toBe(false));
  click('Left: Documents');
  click('Enable automatic filing');
  await vi.waitFor(() => expect(root.textContent).toContain('Configured folders'));
  await vi.waitFor(async () => {
    const { folders } = await client.manageWatchedFolders({ action: 'list' });
    expect(folders.map((folder) => folder.root.uri)).toEqual([
      'file:///Downloads',
      'file:///Documents',
    ]);
  });
  await vi.waitFor(() => expect(root.querySelector('button')?.disabled).toBe(false));
  click('Downloads');
  click('Remove from automatic filing');
  await vi.waitFor(async () => {
    const { folders } = await client.manageWatchedFolders({ action: 'list' });
    expect(folders.map((folder) => folder.root.uri)).toEqual(['file:///Documents']);
  });
});

it('queues only the reviewed assignment with the edited destination', async () => {
  const client = new MockFileManagerClient();
  const manage = client.manageWatchedFolders.bind(client);
  vi.spyOn(client, 'manageWatchedFolders').mockImplementation(async (request) => {
    const response = await manage(request);
    if (request.action === 'collect' && response.preview) {
      response.preview.existingFolders = ['PDFs'];
    }
    return response;
  });
  const location: Location = { providerId: 'mock', uri: 'mock:///Documents' };
  document.body.append(root);
  m.mount(root, {
    view: () => m(WatchedFoldersSettings, { client, paneFolders: { left: location } }),
  });
  await vi.waitFor(() => expect(root.querySelector('button')?.disabled).toBe(false));
  click('Left: Documents');
  click('Suggest a folder structure');
  await vi.waitFor(() => expect(root.textContent).toContain('report.pdf'), { timeout: 3000 });
  const group = root.querySelector<HTMLDetailsElement>('details');
  expect(group?.querySelector('summary')?.textContent).toBe('PDFs · Existing folder (1)');
  expect(group?.open).toBe(false);
  group?.querySelector('summary')?.click();
  expect(group?.open).toBe(true);

  const newFolder = [...root.querySelectorAll('label')]
    .find((label) => label.textContent === 'New destination folder')
    ?.querySelector('input');
  expect(newFolder).toBeDefined();
  if (newFolder) {
    newFolder.value = 'Reports';
    newFolder.dispatchEvent(new Event('input', { bubbles: true }));
  }
  m.redraw.sync();
  click('Add destination');
  const destination = group?.querySelector('select');
  expect(destination?.value).toBe('PDFs');
  if (destination) {
    destination.value = 'Reports';
    destination.dispatchEvent(new Event('change', { bubbles: true }));
  }
  m.redraw.sync();
  const reports = [...root.querySelectorAll('details')].find(
    (details) => details.querySelector('summary')?.textContent === 'Reports · New folder (1)',
  );
  expect(reports?.textContent).toContain('report.pdf');
  const description = reports?.querySelector<HTMLInputElement>(
    'input[type=text], input:not([type])',
  );
  expect(description).toBeDefined();
  if (description) {
    description.value = 'Annual financial reports';
    description.dispatchEvent(new Event('input', { bubbles: true }));
  }
  expect(group?.textContent).not.toContain('report.pdf');
  expect((await client.manageWatchedFolders({ action: 'list' })).folders).toEqual([]);
  click('Approve moves and save');
  await vi.waitFor(async () => {
    const { folders } = await client.manageWatchedFolders({ action: 'list' });
    expect(folders[0]?.classification).toMatchObject({
      useEmbeddings: true,
      allowCloud: false,
      destinations: expect.arrayContaining([
        { folder: 'Reports', description: 'Annual financial reports' },
      ]),
    });
    expect(folders[0]?.pending).toMatchObject([
      { assignment: { folder: 'Reports', source: { uri: 'mock:///Documents/report.pdf' } } },
    ]);
  });
});

it('shows an offline model warning beside the cleanup button and supports retry', async () => {
  const client = new MockFileManagerClient();
  const manage = client.manageWatchedFolders.bind(client);
  const location: Location = { providerId: 'mock', uri: 'mock:///Documents' };
  vi.spyOn(client, 'manageWatchedFolders').mockImplementation(async (request) => {
    if (request.action === 'collect') {
      throw toCommandError('manage_watched_folders', {
        code: 'platformOperationFailed',
        message: 'LLM transport failed',
        details: { reason: 'llmTransport' },
      });
    }
    return manage(request);
  });
  document.body.append(root);
  m.mount(root, {
    view: () => m(WatchedFoldersSettings, { client, paneFolders: { left: location } }),
  });
  await vi.waitFor(() => expect(root.querySelector('button')?.disabled).toBe(false));
  click('Left: Documents');
  click('Suggest a folder structure');
  await vi.waitFor(
    () => {
      const alert = root.querySelector('[role=alert]');
      expect(alert?.textContent).toContain('The AI service could not be reached.');
      expect(alert?.previousElementSibling?.textContent).toBe('Suggest a folder structure');
    },
    { timeout: 3000 },
  );
  vi.mocked(client.manageWatchedFolders).mockImplementation(manage);
  click('Suggest a folder structure');
  await vi.waitFor(() => expect(root.textContent).toContain('report.pdf'), { timeout: 3000 });
  expect(root.querySelector('[role=alert]')).toBeNull();
});
