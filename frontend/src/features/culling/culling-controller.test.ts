import { describe, expect, it, vi } from 'vitest';
import type { Location, PhotoCulling, StartOperationRequest } from '../../models';
import { createCullingController } from './culling-controller';
import { NO_CULLING_FILTER } from './culling-model';
import { photoEntry } from './culling-test-support';

function setup() {
  const values = new Map<string, PhotoCulling>();
  const started: StartOperationRequest[] = [];
  const onError = vi.fn();
  const controller = createCullingController({
    read: (locations: readonly Location[]) =>
      Promise.resolve(
        locations.map(
          (location) =>
            values.get(location.uri) ?? { location, rating: 0, flag: 'none', label: 'none' },
        ),
      ),
    start: (request) => {
      started.push(request);
      for (const location of request.sources) {
        values.set(location.uri, {
          location,
          rating: request.photoCulling?.rating ?? 0,
          flag: request.photoCulling?.flag ?? 'none',
          label: request.photoCulling?.label ?? 'none',
        });
      }
      return Promise.resolve({
        id: `op-${started.length}`,
        kind: 'cullPhotos',
        state: 'completed',
        sources: [],
        progress: { completedItems: 0, completedBytes: 0 },
        conflictPolicy: 'ask',
        createdAt: '2026-01-01T00:00:00Z',
      });
    },
    redraw: () => undefined,
    onError,
  });
  return { controller, started, values, onError };
}

const jpg = photoEntry('a.jpg');
const raw = photoEntry('a.cr3');
const other = photoEntry('b.jpg');
const listing = [jpg, raw, other];

describe('culling controller', () => {
  it('writes to both files of a pair', async () => {
    const { controller, started } = setup();
    const shown = controller.present('tab', listing, { pairs: true, filter: true });
    expect(shown).toEqual([jpg, other]);
    await controller.apply('tab', [jpg], { kind: 'rating', rating: 4 });
    expect(started[0]?.sources).toEqual([jpg.location, raw.location]);
    expect(started[0]?.photoCulling).toEqual({ rating: 4 });
    expect(controller.cullingFor(jpg)?.rating).toBe(4);
    expect(controller.withPartnerLocations('tab', [jpg.location])).toEqual([
      jpg.location,
      raw.location,
    ]);
    controller.present('tab', listing, { pairs: false, filter: false });
    expect(controller.withPartnerLocations('tab', [jpg.location])).toEqual([jpg.location]);
  });

  it('filters per tab', async () => {
    const { controller } = setup();
    await controller.apply('tab', [other], { kind: 'flag', flag: 'pick' });
    controller.setFilter('tab', { ...NO_CULLING_FILTER, flag: 'picks' });
    const how = { pairs: false, filter: true };
    expect(controller.present('tab', listing, how)).toEqual([other]);
    expect(controller.present('elsewhere', listing, how)).toEqual(listing);
  });

  it('collects rejects with their RAW partners', async () => {
    const { controller, values } = setup();
    values.set(jpg.location.uri, {
      location: jpg.location,
      rating: 0,
      flag: 'reject',
      label: 'none',
    });
    await expect(controller.rejectsOf(listing)).resolves.toEqual([jpg, raw]);
  });
});
