import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import type { NameIndex, NameIndexChoice } from '../../models/name-index';
import { NameIndexSettings } from './name-index-settings';

let root: HTMLElement;

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

function button(label: string): HTMLElement | undefined {
  return [...root.querySelectorAll<HTMLElement>('button, a')].find((it) =>
    it.textContent?.includes(label),
  );
}

describe('NameIndexSettings', () => {
  it('starts off, indexes a pane folder and turns off again', async () => {
    let index: NameIndex = { folders: [], excluded: [], alwaysExcluded: ['.git'] };
    const configureNameIndex = vi.fn((choice: NameIndexChoice) => {
      index = {
        ...index,
        folders: choice.folders.map((location) => ({
          location,
          state: 'ready' as const,
          entries: 3,
          bytes: 90,
        })),
      };
      return Promise.resolve(index);
    });
    const client = {
      getNameIndex: () => Promise.resolve(index),
      configureNameIndex,
    } as unknown as FileManagerClient;
    const location = { providerId: 'file', uri: 'file:///home/me/code' };
    root = document.body.appendChild(document.createElement('div'));
    m.mount(root, {
      view: () =>
        m(NameIndexSettings, { client, paneFolders: { left: location, right: location } }),
    });
    await flush();
    m.redraw.sync();
    expect(root.textContent).toContain('Off');

    button('/home/me/code')?.click();
    await flush();
    m.redraw.sync();
    expect(configureNameIndex).toHaveBeenLastCalledWith({ folders: [location], excluded: [] });
    expect(root.textContent).toContain('3 names');

    button('Turn off')?.click();
    await flush();
    expect(configureNameIndex).toHaveBeenLastCalledWith({ folders: [], excluded: [] });
  });
});
