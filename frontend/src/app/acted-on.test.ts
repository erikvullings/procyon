import { describe, expect, it } from 'vitest';

import { actedOn } from './acted-on';

const entries = [{ id: 'a' }, { id: 'b' }];

describe('actedOn', () => {
  it('takes the selection when there is one', () => {
    expect(actedOn([{ id: 'b' }], entries, 'a')).toEqual([{ id: 'b' }]);
  });

  it('takes the entry under the cursor when nothing is selected', () => {
    expect(actedOn([], entries, 'b')).toEqual([{ id: 'b' }]);
    expect(actedOn([], entries, undefined)).toEqual([]);
  });
});
