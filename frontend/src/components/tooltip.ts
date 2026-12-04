import m from 'mithril';
import { formatBindingShortcut } from '../features/commands/shortcut-label';
import type { SelectionPlatform } from '../features/selection/keybindings';
import { visibleBounds } from './floating-position';

/** Where tooltips learn the live (user-remappable) binding of an action, and the host platform. */
export type TooltipShortcutSource = {
  /** The stored binding (`CTRL+T`) currently assigned to the action, if any. */
  readonly bindingFor: (actionId: string) => string | undefined;
  readonly platform: () => SelectionPlatform;
};

let shortcutSource: TooltipShortcutSource | undefined;

/** Registered once by the app shell, so any tooltip can name an action's current shortcut. */
export function configureTooltipShortcuts(source: TooltipShortcutSource | undefined): void {
  shortcutSource = source;
}

/** `label (Cmd+T)` for a stored binding string, or just `label` when there is none. */
export function labelWithBinding(label: string, binding: string | undefined): string {
  if (binding === undefined) return label;
  return `${label} (${formatBindingShortcut(binding, shortcutSource?.platform() ?? 'unknown')})`;
}

/** `label` plus the shortcut currently assigned to `actionId`, as the tooltip text. */
export function labelWithActionShortcut(label: string, actionId: string): string {
  return labelWithBinding(label, shortcutSource?.bindingFor(actionId));
}

/** A tooltip that also reports the shortcut currently assigned to `actionId`. */
export function actionTooltip(
  actionId: string,
  label: string,
  child: m.Children,
  extraAttrs?: m.Attributes,
): m.Vnode {
  return tooltip(labelWithActionShortcut(label, actionId), child, extraAttrs);
}

/**
 * Wraps `child` in an anchor that shows `label` as a tooltip on hover/focus (native `title`
 * tooltips are unreliable across browsers/webviews).
 *
 * The tooltip itself renders into a single `body`-level portal element, positioned with
 * `getBoundingClientRect` on show, rather than as a `::after` pseudo-element painted on the
 * wrapper in place. Two independent things in this app clip an in-place tooltip before it can
 * ever be seen: an icon button's own `waves-effect` ripple class sets `overflow: hidden` on the
 * button, and several containers a tooltip-bearing control lives inside (e.g. the pane tab
 * strip's horizontally-scrolling `.fm-pane-tabs`) set `overflow-x: hidden` for unrelated reasons
 * - which, per the CSS overflow spec, forces the *other* axis from `visible` to `auto` too,
 * clipping vertically as a side effect. A `position: fixed` portal outside the whole DOM subtree
 * sidesteps both without touching that unrelated layout.
 *
 * The wrapper still carries `label` as `data-tooltip` (unused for rendering) so tests can assert
 * which control owns which tooltip without needing to simulate hover/focus.
 */
/** How long a hover or focus must last before the tooltip opens, so passing over a control is quiet. */
export const TOOLTIP_DELAY_MS = 800;

export function tooltip(label: string, child: m.Children, extraAttrs?: m.Attributes): m.Vnode {
  return m(
    'span.fm-tooltip',
    {
      ...extraAttrs,
      'data-tooltip': label,
      onmouseenter: (event: MouseEvent) => scheduleTooltip(event.currentTarget, label),
      onmouseleave: hideTooltipPortal,
      onfocusin: (event: FocusEvent) => scheduleTooltip(event.currentTarget, label),
      onfocusout: hideTooltipPortal,
      // Acting on the control answers what the tooltip described, and the popup it may open (a
      // menu, a dialog) must not stay covered by it. Runs after the mousedown-time focus that
      // would otherwise show it again.
      onclick: hideTooltipPortal,
    },
    child,
  );
}

let portal: HTMLDivElement | undefined;
let pending: ReturnType<typeof setTimeout> | undefined;

function scheduleTooltip(target: EventTarget | null, label: string): void {
  cancelPending();
  pending = setTimeout(() => {
    pending = undefined;
    showTooltipPortal(target, label);
  }, TOOLTIP_DELAY_MS);
}

function cancelPending(): void {
  if (pending === undefined) return;
  clearTimeout(pending);
  pending = undefined;
}

function ensurePortal(): HTMLDivElement {
  if (portal?.isConnected) return portal;
  const created = document.createElement('div');
  created.className = 'fm-tooltip-portal';
  created.setAttribute('role', 'tooltip');
  document.body.appendChild(created);
  portal = created;
  return created;
}

function showTooltipPortal(target: EventTarget | null, label: string): void {
  if (!(target instanceof HTMLElement)) return;
  const element = ensurePortal();
  element.textContent = label;
  element.style.display = 'block';
  const anchorRect = target.getBoundingClientRect();
  const portalRect = element.getBoundingClientRect();
  const bounds = visibleBounds(
    { left: 0, top: 0, right: window.innerWidth, bottom: window.innerHeight },
    4,
  );
  const left = Math.max(
    bounds.left,
    Math.min(
      anchorRect.left + anchorRect.width / 2 - portalRect.width / 2,
      bounds.right - portalRect.width,
    ),
  );
  const below = anchorRect.bottom + 6;
  const above = anchorRect.top - portalRect.height - 6;
  const preferAbove = target.dataset.tooltipPlacement === 'above';
  const fitsBelow = below + portalRect.height <= bounds.bottom;
  const fitsAbove = above >= bounds.top;
  const top = preferAbove
    ? fitsAbove || !fitsBelow
      ? above
      : below
    : fitsBelow || !fitsAbove
      ? below
      : above;
  element.style.left = `${left}px`;
  element.style.top = `${Math.max(bounds.top, Math.min(top, bounds.bottom - portalRect.height))}px`;
}

function hideTooltipPortal(): void {
  cancelPending();
  if (portal === undefined) return;
  portal.style.display = 'none';
}
