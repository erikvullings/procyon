import m from 'mithril';
import { describe, expect, it } from 'vitest';

import { renderShellDialogs, type ShellDialog } from './shell-chrome';

describe('renderShellDialogs', () => {
  const dialog = (id: string, when?: () => boolean): ShellDialog => ({
    id,
    ...(when === undefined ? {} : { when }),
    render: () => m('div', { id }),
  });

  it('draws every dialog without a condition and skips those whose condition is false', () => {
    const rendered = renderShellDialogs([
      dialog('always'),
      dialog('open', () => true),
      dialog('closed', () => false),
    ]);

    expect(rendered.map((vnode) => (vnode as m.Vnode<{ id: string }>).attrs.id)).toEqual([
      'always',
      'open',
    ]);
  });

  it('evaluates conditions on every call, so a dialog appears when its state flips', () => {
    let open = false;
    const table = [dialog('late', () => open)];

    expect(renderShellDialogs(table)).toHaveLength(0);
    open = true;
    expect(renderShellDialogs(table)).toHaveLength(1);
  });
});
