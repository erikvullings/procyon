import { describe, expect, it } from 'vitest';
import type { LanOffer } from '../../models';
import { newOffers } from './lan-offers';

const offer = (id: string): LanOffer => ({ id, name: 'PC', items: ['a'], files: 1, bytes: 1 });

describe('newOffers', () => {
  it('reports each offer once, also after it was answered', () => {
    const seen = new Set<string>();

    expect(newOffers(seen, [offer('1')])).toEqual([offer('1')]);
    expect(newOffers(seen, [offer('1'), offer('2')])).toEqual([offer('2')]);
    expect(newOffers(seen, [])).toEqual([]);
  });
});
