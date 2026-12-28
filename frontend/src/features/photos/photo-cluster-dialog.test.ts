import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { setLocale } from '../../i18n';
import type { PhotoClusterController } from './photo-cluster-controller';
import { PhotoClusterBody } from './photo-cluster-dialog';

let root: HTMLElement;

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('photo cluster map as a list (task 0530)', () => {
  it('offers the photos of the map as a sortable table', () => {
    setLocale('en');
    const points = ['b.jpg', 'a.jpg'].map((name, cluster) => ({
      x: cluster,
      y: cluster,
      cluster,
      location: { providerId: 'file', uri: `mock:///${name}` },
    }));
    const pick = vi.fn();
    const controller = {
      state: {
        phase: 'ready',
        visible: true,
        truncated: false,
        options: {
          minClusters: 2,
          maxClusters: 5,
          tagWeight: 1,
          timeWeight: 0,
          locationWeight: 0,
        },
        result: { points, clusters: [], skipped: 0 },
        selectedCluster: undefined,
        focused: undefined,
        foldersPhase: 'idle',
      },
      canCreateFolders: false,
      membersOf: () => [],
      hover: vi.fn(),
      pick,
    } as unknown as PhotoClusterController;
    root = document.createElement('div');
    document.body.appendChild(root);
    m.mount(root, {
      view: () => m(PhotoClusterBody, { controller, client: { getThumbnail: vi.fn() } }),
    });
    root.querySelector<HTMLButtonElement>('[data-view="list"]')?.click();
    m.redraw.sync();

    const names = () => [...root.querySelectorAll('tbody th')].map((cell) => cell.textContent);
    expect(root.querySelector('canvas')).toBeNull();
    expect(names()).toEqual(['b.jpg', 'a.jpg']);
    root.querySelector<HTMLButtonElement>('thead th button')?.click();
    m.redraw.sync();
    expect(names()).toEqual(['a.jpg', 'b.jpg']);
    root.querySelector<HTMLButtonElement>('tbody th button')?.click();
    expect(pick).toHaveBeenCalledWith(points[1]);
  });
});
