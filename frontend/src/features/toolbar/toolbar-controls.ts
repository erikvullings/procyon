import m, { type Children, type Vnode } from 'mithril';
import { IconButton } from 'mithril-materialized';
import { tooltip } from '../../components/tooltip';
import type { ToolbarLabelMode, ToolbarLayoutItem } from '../../models/toolbar-layout';
import type { ToolbarOverflowItem } from './toolbar-overflow';

/** One button the toolbar can place: a built-in control or a registered action. */
export interface ToolbarControl {
  /** Plain name, shown as the label in icon-and-text mode and as the accessible name. */
  readonly label: string;
  /** Tooltip text, usually the label with its shortcut. */
  readonly tooltip: string;
  readonly icon: Children;
  readonly disabled?: boolean;
  /** Set for toggles (e.g. the basket tab being open). */
  readonly pressed?: boolean;
  readonly className?: string;
  readonly onclick: () => void;
}

/**
 * Placeholder for a layout entry with no control behind it, such as an action from a plugin that
 * is no longer installed. It stays visible (disabled) so the person can see and remove it.
 */
export const missingToolbarControl = (actionId: string): ToolbarControl => ({
  label: actionId,
  tooltip: actionId,
  icon: '?',
  disabled: true,
  onclick: () => undefined,
});

export const renderToolbarButton = (control: ToolbarControl, labels: ToolbarLabelMode): Vnode =>
  tooltip(
    control.tooltip,
    m(
      IconButton,
      {
        className: [control.className, labels === 'icon-text' ? 'fm-toolbar-with-label' : '']
          .filter(Boolean)
          .join(' '),
        disabled: control.disabled === true,
        'aria-label': control.label,
        'aria-pressed': control.pressed === undefined ? undefined : String(control.pressed),
        onclick: control.onclick,
      },
      labels === 'icon-text'
        ? [control.icon, m('span.fm-toolbar-label', control.label)]
        : control.icon,
    ),
  );

/**
 * Renders the toolbar entries that stay on the bar (the caller passes the items before the overflow
 * marker). Separators are kept; the marker itself is never rendered here.
 */
export const renderToolbarItems = (
  items: readonly ToolbarLayoutItem[],
  controlFor: (actionId: string) => ToolbarControl | undefined,
): Vnode[] =>
  items.flatMap((item): Vnode[] => {
    if (item.kind === 'separator') {
      return [
        m('.fm-toolbar-separator', {
          role: 'separator',
          'aria-orientation': 'vertical',
        }),
      ];
    }
    if (item.kind === 'overflow') return [];
    const control = controlFor(item.actionId) ?? missingToolbarControl(item.actionId);
    return [renderToolbarButton(control, item.labels)];
  });

/** The overflow menu's entry for one control, which always shows its label. */
export const overflowItemFor = (id: string, control: ToolbarControl): ToolbarOverflowItem => ({
  id,
  label: control.label,
  icon: control.icon,
  disabled: control.disabled === true,
  pressed: control.pressed === true,
  onclick: control.onclick,
});

/**
 * Splits the bar's entries so that at most `limit` actions stay inline. Actions past the limit are
 * returned as overflowed, and separators after the cut are dropped. No limit keeps everything.
 */
export function limitInlineActions(
  items: readonly ToolbarLayoutItem[],
  limit: number | undefined,
): { inline: ToolbarLayoutItem[]; overflowed: string[] } {
  if (limit === undefined) return { inline: [...items], overflowed: [] };
  const inline: ToolbarLayoutItem[] = [];
  const overflowed: string[] = [];
  let shown = 0;
  for (const item of items) {
    if (item.kind === 'action') {
      if (shown < limit) {
        inline.push(item);
        shown += 1;
      } else {
        overflowed.push(item.actionId);
      }
    } else if (overflowed.length === 0) {
      inline.push(item);
    }
  }
  // A divider with nothing visible after it would dangle at the end of the bar.
  while (inline.at(-1)?.kind === 'separator') inline.pop();
  return { inline, overflowed };
}

/**
 * The inline action count after one measuring pass. An overflowing bar drops one action per pass,
 * starting from the full count; a bar that fits keeps its count. Zero is the floor.
 */
export function nextVisibleCount(
  current: number | undefined,
  total: number,
  overflowing: boolean,
): number | undefined {
  if (!overflowing) return current;
  const base = current ?? total;
  return Math.max(0, base - 1);
}

const resizeObservers = new WeakMap<HTMLElement, ResizeObserver>();

/**
 * Calls `onResize` when the toolbar that holds `group` changes width, so the bar can show every
 * action again and shed whatever no longer fits. Absent in non-DOM environments, where nothing
 * is measured anyway.
 */
export function watchToolbarResize(group: HTMLElement, onResize: () => void): void {
  if (typeof ResizeObserver === 'undefined') return;
  const toolbar = group.closest<HTMLElement>('.fm-workspace-toolbar') ?? group;
  const observer = new ResizeObserver(() => onResize());
  observer.observe(toolbar);
  resizeObservers.set(group, observer);
}

export function unwatchToolbarResize(group: HTMLElement): void {
  resizeObservers.get(group)?.disconnect();
  resizeObservers.delete(group);
}

/**
 * Whether the group's natural width exceeds the room the toolbar leaves for it. The group keeps its
 * natural width (it does not shrink itself), so this compares what it needs with what its siblings
 * leave, not with its own clipped width.
 */
export function overflowsToolbar(group: HTMLElement): boolean {
  const toolbar = group.parentElement;
  if (toolbar === null) return false;
  const style = getComputedStyle(toolbar);
  const gap = Number.parseFloat(style.columnGap) || 0;
  const padding =
    (Number.parseFloat(style.paddingLeft) || 0) + (Number.parseFloat(style.paddingRight) || 0);
  const siblings = [...toolbar.children].filter(
    (child) =>
      child !== group &&
      !child.classList.contains('fm-toolbar-spacer') &&
      child.getBoundingClientRect().width > 0,
  );
  const used = siblings.reduce((sum, child) => sum + child.getBoundingClientRect().width, 0);
  const available = toolbar.clientWidth - padding - used - gap * siblings.length;
  return group.getBoundingClientRect().width > available;
}
