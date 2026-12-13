import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { PhotoRecordSection } from './photo-record-view';

const roots: HTMLElement[] = [];

afterEach(() => {
  for (const root of roots) {
    m.mount(root, null);
    root.remove();
  }
  roots.length = 0;
});

describe('PhotoRecordSection compact', () => {
  it('shows the description and tags on one line under the photo', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    const root = document.createElement('div');
    document.body.appendChild(root);
    roots.push(root);
    m.mount(root, {
      view: () =>
        m(PhotoRecordSection, {
          client,
          compact: true,
          location: { providerId: 'mock', uri: 'mock:///photos/a.jpg' },
        }),
    });
    await waitForText(root, 'Two people on a beach');
    expect(root.querySelector('.fm-photo-record--strip')?.textContent).toContain('beach');
    expect(root.querySelector('.fm-photo-record__origin')).toBeNull();
  });
});

describe('PhotoRecordSection follows the photo', () => {
  it('asks for the caption of each photo the viewer moves to', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    const fetched = vi.spyOn(client, 'getPhotoRecord');
    const root = document.createElement('div');
    document.body.appendChild(root);
    roots.push(root);
    let uri = 'mock:///photos/a.jpg';
    m.mount(root, {
      view: () =>
        m(PhotoRecordSection, {
          client,
          compact: true,
          location: { providerId: 'mock', uri },
        }),
    });
    await waitForText(root, 'Two people on a beach');
    uri = 'mock:///photos/b.jpg';
    m.redraw();
    await vi.waitFor(() =>
      expect(fetched).toHaveBeenLastCalledWith({ providerId: 'mock', uri: 'mock:///photos/b.jpg' }),
    );
  });
});

async function waitForText(root: HTMLElement, text: string): Promise<void> {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    if (root.textContent?.includes(text)) return;
    await new Promise((resolve) => setTimeout(resolve, 5));
    m.redraw();
  }
  throw new Error(`"${text}" never appeared`);
}
