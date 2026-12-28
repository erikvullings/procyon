import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { GeocodeResponse } from '../../models';
import { MapSearch, type MapSearchAttrs } from './map-search';

const answer: GeocodeResponse = {
  places: [{ name: '<img src=x>', detail: 'Netherlands', longitude: 5, latitude: 52 }],
  attribution: 'Search by Photon',
};

describe('MapSearch', () => {
  let root: HTMLElement;
  let time = 0;

  const type = (value: string): void => {
    const input = root.querySelector('input') as HTMLInputElement;
    input.value = value;
    input.dispatchEvent(new Event('input'));
  };

  const mount = (attrs: MapSearchAttrs): void => {
    m.mount(root, { view: () => m(MapSearch, attrs) });
  };

  beforeEach(() => {
    vi.useFakeTimers();
    // Each test starts long after the previous one's request.
    time += 60_000;
    vi.setSystemTime(time);
    root = document.createElement('div');
    document.body.append(root);
  });

  afterEach(() => {
    m.mount(root, null);
    root.remove();
    vi.useRealTimers();
  });

  it('sends nothing until the person types, and only the last text after a pause', async () => {
    const search = vi.fn(async () => answer);
    mount({ search, onPick: vi.fn() });
    await vi.advanceTimersByTimeAsync(5000);
    type('U');
    await vi.advanceTimersByTimeAsync(5000);
    expect(search).not.toHaveBeenCalled();
    type('Ut');
    await vi.advanceTimersByTimeAsync(200);
    type('Utr');
    await vi.advanceTimersByTimeAsync(400);
    expect(search).toHaveBeenCalledExactlyOnceWith('Utr', expect.any(AbortSignal));
  });

  it('keeps requests a second apart', async () => {
    const search = vi.fn(async () => answer);
    mount({ search, onPick: vi.fn() });
    type('one');
    await vi.advanceTimersByTimeAsync(400);
    type('two');
    await vi.advanceTimersByTimeAsync(900);
    expect(search).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(100);
    expect(search).toHaveBeenCalledTimes(2);
  });

  it('lists places as text with the attribution and picks one', async () => {
    const onPick = vi.fn();
    mount({ search: async () => answer, onPick });
    type('img');
    await vi.advanceTimersByTimeAsync(400);
    m.redraw.sync();
    expect(root.querySelector('img')).toBeNull();
    expect(root.textContent).toContain('<img src=x>');
    expect(root.textContent).toContain('Search by Photon');
    root.querySelector<HTMLButtonElement>('li button')?.click();
    expect(onPick).toHaveBeenCalledExactlyOnceWith(answer.places[0]);
  });

  it('reports a failed search', async () => {
    mount({
      search: async () => {
        throw new Error('offline');
      },
      onPick: vi.fn(),
    });
    type('here');
    await vi.advanceTimersByTimeAsync(400);
    m.redraw.sync();
    expect(root.querySelector('[role="alert"]')).not.toBeNull();
  });
});
