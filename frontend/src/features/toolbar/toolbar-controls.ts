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
