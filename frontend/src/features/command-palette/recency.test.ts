import { beforeEach, describe, expect, it } from 'vitest';
import { CommandRecency } from './recency';

describe('CommandRecency', () => {
  beforeEach(() => localStorage.clear());

  it('remembers used commands across restarts', () => {
    new CommandRecency().set('core.copy', 5);

    expect(new CommandRecency().get('core.copy')).toBe(5);
  });

  it('starts empty from damaged storage', () => {
    localStorage.setItem('fm.recentCommands', '{oops');

    expect(new CommandRecency().size).toBe(0);
  });
});
