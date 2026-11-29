import { describe, expect, it } from 'vitest';
import { ACTION_ICON_MARKUP } from './action-icons';

describe('action icons', () => {
  it('gives every mapped action its own icon', () => {
    const markup = Object.values(ACTION_ICON_MARKUP);
    expect(new Set(markup).size).toBe(markup.length);
  });

  it('covers the core and client actions the toolbar can place', () => {
    expect(ACTION_ICON_MARKUP['core.copy']).toBeDefined();
    expect(ACTION_ICON_MARKUP['client.back']).toBeDefined();
    expect(ACTION_ICON_MARKUP['core.palette']).toBeDefined();
    expect(ACTION_ICON_MARKUP['client.openSettings']).toBeDefined();
    expect(ACTION_ICON_MARKUP['core.favourites']).toBeDefined();
  });
});
