// @vitest-environment jsdom
import m, { type Vnode } from 'mithril';
import { describe, expect, it, vi } from 'vitest';
import type { ToolbarLayoutItem } from '../../models/toolbar-layout';
import { overflowItemFor, renderToolbarItems, type ToolbarControl } from './toolbar-controls';

const control = (label: string, overrides: Partial<ToolbarControl> = {}): ToolbarControl => ({
  label,
  tooltip: label,
  icon: 'I',
  onclick: vi.fn(),
  ...overrides,
});

type Attrs = Record<string, unknown>;

const isVnode = (node: unknown): node is Vnode =>
  typeof node === 'object' && node !== null && 'tag' in node;

/** Every vnode in the tree, depth first, so tests can look for a class or attribute anywhere. */
const walk = (node: unknown, found: Vnode[] = []): Vnode[] => {
  if (Array.isArray(node)) {
    for (const child of node) walk(child, found);
  } else if (isVnode(node)) {
    found.push(node);
    walk(node.children, found);
  }
  return found;
};

const attrsOf = (vnode: Vnode): Attrs => (vnode.attrs ?? {}) as Attrs;

describe('renderToolbarItems', () => {
  it('renders a placed action and keeps separators in order', () => {
    const items: ToolbarLayoutItem[] = [
      { kind: 'action', actionId: 'core.copy', labels: 'icon' },
      { kind: 'separator' },
      { kind: 'action', actionId: 'core.parent', labels: 'icon' },
    ];
    const rendered = renderToolbarItems(items, (id) => control(id));
    const separators = walk(rendered).filter((vnode) => attrsOf(vnode)['role'] === 'separator');
    expect(separators).toHaveLength(1);
    expect(rendered).toHaveLength(3);
  });

  it('shows the label next to the icon only in icon-and-text mode', () => {
    const labelled = (labels: 'icon' | 'icon-text'): boolean => {
      const host = document.createElement('div');
      m.render(
        host,
        renderToolbarItems([{ kind: 'action', actionId: 'core.copy', labels }], () =>
          control('Copy'),
        ),
      );
      const text = host.querySelector('.fm-toolbar-label')?.textContent;
      m.render(host, null);
      return text === 'Copy';
    };
    expect(labelled('icon')).toBe(false);
    expect(labelled('icon-text')).toBe(true);
  });

  it('renders an action with no control as a disabled placeholder instead of dropping it', () => {
    const rendered = renderToolbarItems(
      [{ kind: 'action', actionId: 'plugin.gone', labels: 'icon' }],
      () => undefined,
    );
    expect(walk(rendered).some((vnode) => attrsOf(vnode)['disabled'] === true)).toBe(true);
  });

  it('never renders the overflow marker inline', () => {
    expect(renderToolbarItems([{ kind: 'overflow' }], (id) => control(id))).toEqual([]);
  });

  it('keeps a disabled control disabled', () => {
    const rendered = renderToolbarItems(
      [{ kind: 'action', actionId: 'core.copy', labels: 'icon' }],
      () => control('Copy', { disabled: true }),
    );
    expect(walk(rendered).some((vnode) => attrsOf(vnode)['disabled'] === true)).toBe(true);
  });
});

describe('overflowItemFor', () => {
  it('carries the label, state and handler into an overflow entry', () => {
    const onclick = vi.fn();
    const item = overflowItemFor('core.copy', control('Copy', { disabled: true, onclick }));
    expect(item).toMatchObject({ id: 'core.copy', label: 'Copy', disabled: true });
    item.onclick();
    expect(onclick).toHaveBeenCalledOnce();
  });
});
