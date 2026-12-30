import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setLocale } from '../../i18n';
import type { EntrySummary, Location } from '../../models';
import { CleanupReportDialog } from './cleanup-report-dialog';

let root: HTMLElement;

beforeEach(() => {
  setLocale('en');
  localStorage.clear();
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const entry = (name: string, kind: EntrySummary['kind'], size = 0): EntrySummary => ({
  id: name,
  location: { providerId: 'local', uri: `file:///folder/${name}` },
  name,
  kind,
  size,
  hidden: false,
  readOnly: false,
  metadataRevision: 0,
});

const tab = (label: string): HTMLButtonElement => {
  const found = [...document.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
    (button) => button.textContent === label,
  );
  if (found === undefined) throw new Error(`no tab ${label}`);
  return found;
};

describe('CleanupReportDialog', () => {
  it('lists empty folders and hands the selection to the trash flow', async () => {
    const trash = vi.fn<(locations: readonly Location[]) => void>();
    const close = vi.fn();
    m.mount(root, {
      view: () =>
        m(CleanupReportDialog, {
          folderName: 'folder',
          folder: { providerId: 'local', uri: 'file:///folder' },
          partial: false,
          entries: [
            entry('full', 'directory'),
            entry('hollow', 'directory'),
            entry('a', 'file', 5),
          ],
          countFiles: async (location) => (location.uri.endsWith('full') ? 3 : 0),
          trash,
          deletePermanently: vi.fn(),
          close,
        }),
    });

    tab('Folders without files').click();
    await vi.waitFor(() =>
      expect([...document.querySelectorAll('.fm-cleanup-name')].map((n) => n.textContent)).toEqual([
        'hollow',
      ]),
    );
    document.querySelector<HTMLInputElement>('.fm-cleanup-list input')?.click();
    await vi.waitFor(() =>
      expect(document.querySelector<HTMLButtonElement>('.fm-cleanup-trash')?.disabled).toBe(false),
    );
    document.querySelector<HTMLButtonElement>('.fm-cleanup-trash')?.click();

    await vi.waitFor(() =>
      expect(trash).toHaveBeenCalledWith([{ providerId: 'local', uri: 'file:///folder/hollow' }]),
    );
    expect(close).toHaveBeenCalled();
  });

  const mount = (
    entries: EntrySummary[],
    countFiles: (location: Location) => Promise<number>,
    trash = vi.fn<(locations: readonly Location[]) => void>(),
  ) => {
    m.mount(root, {
      view: () =>
        m(CleanupReportDialog, {
          folderName: 'folder',
          folder: { providerId: 'local', uri: 'file:///folder' },
          partial: false,
          entries,
          countFiles,
          trash,
          deletePermanently: vi.fn(),
          close: vi.fn(),
        }),
    });
    return trash;
  };
  const checkbox = () => document.querySelector<HTMLInputElement>('.fm-cleanup-list input');
  const trashButton = () => document.querySelector<HTMLButtonElement>('.fm-cleanup-trash');

  it('drops the selection when another tab is shown', async () => {
    mount([entry('a.log', 'file', 5)], async () => 0);
    checkbox()?.click();
    await vi.waitFor(() => expect(trashButton()?.disabled).toBe(false));
    tab('Largest').click();
    await vi.waitFor(() => expect(trashButton()?.disabled).toBe(true));
  });

  it('leaves a folder alone that was filled after it was counted', async () => {
    let files = 0;
    const trash = mount([entry('hollow', 'directory')], async () => files);
    tab('Folders without files').click();
    await vi.waitFor(() => expect(checkbox()).not.toBeNull());
    checkbox()?.click();
    await vi.waitFor(() => expect(trashButton()?.disabled).toBe(false));
    files = 1;
    trashButton()?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(trash).not.toHaveBeenCalled();
  });
});
