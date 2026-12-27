import { describe, expect, it } from 'vitest';
import { searchColours } from './search-colours';

describe('search colours', () => {
  it('hands the addon only colours it can parse', () => {
    expect(searchColours({ selection: '#abcdef', cursor: 'rgb(1, 2, 3)' })).toEqual({
      match: '#abcdef',
      activeBorder: '#d18616',
    });
  });
});
