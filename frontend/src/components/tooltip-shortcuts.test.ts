import { afterEach, describe, expect, it } from 'vitest';
import { configureTooltipShortcuts, labelWithActionShortcut, labelWithBinding } from './tooltip';

describe('tooltip shortcuts', () => {
  afterEach(() => configureTooltipShortcuts(undefined));

  it('appends the live binding of an action, in the host platform wording', () => {
    configureTooltipShortcuts({
      bindingFor: (id) => (id === 'core.newTab' ? 'CTRL+T' : undefined),
      platform: () => 'macos',
    });
    expect(labelWithActionShortcut('New tab', 'core.newTab')).toBe('New tab (Cmd+T)');
    expect(labelWithActionShortcut('Refresh', 'core.refresh')).toBe('Refresh');
  });

  it('formats fixed bindings and leaves unbound labels alone', () => {
    configureTooltipShortcuts({ bindingFor: () => undefined, platform: () => 'windows' });
    expect(labelWithBinding('Match case', 'CTRL+ALT+C')).toBe('Match case (Ctrl+Alt+C)');
    expect(labelWithBinding('Next', undefined)).toBe('Next');
  });
});
