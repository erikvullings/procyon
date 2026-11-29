import m from 'mithril';

export interface TickBoxAttrs {
  /** `mixed` shows a dash: some of a selection has the state and some does not. */
  readonly checked: boolean | 'mixed';
  /** Receives the new state. The whole row toggles, not only the box. */
  readonly onToggle: (checked: boolean) => void;
  readonly disabled?: boolean;
  /** Accessible name of the box, when the visible label is not plain text. */
  readonly name?: string;
  /** Id of an element that describes the box (for example help text). */
  readonly describedBy?: string;
  /** Element id of the box, for labels and tests that address it directly. */
  readonly id?: string;
  /** Extra classes for the row, used for layout such as grid columns. */
  readonly className?: string;
  /** Visible label, displayed beside the box. */
  readonly label?: m.Children;
  /** Mithril key, when the row is rendered in a keyed list. */
  readonly key?: string | number;
}

/**
 * The app's one checkbox. It is drawn here rather than by mithril-materialized,
 * whose checkbox styling changes size and position between states and cannot
 * be relied on to match the rest of the app. The box is a `role="checkbox"`
 * element, so Space and Enter toggle it and assistive technology reads it as a
 * checkbox. Styles live in `theme.css` under "Tick box".
 */
export function tickBox(attrs: TickBoxAttrs): m.Vnode {
  const toggle = (): void => {
    if (attrs.disabled !== true) attrs.onToggle(attrs.checked !== true);
  };
  return m(
    'div',
    {
      key: attrs.key,
      className: ['fm-tick-row', attrs.className].filter(Boolean).join(' '),
      onclick: toggle,
      'data-disabled': attrs.disabled === true ? 'true' : undefined,
    },
    [
      m(
        'span.fm-tick',
        {
          id: attrs.id,
          role: 'checkbox',
          'aria-checked': attrs.checked === 'mixed' ? 'mixed' : String(attrs.checked),
          'aria-disabled': attrs.disabled === true ? 'true' : undefined,
          'aria-label': attrs.name ?? (typeof attrs.label === 'string' ? attrs.label : undefined),
          'aria-describedby': attrs.describedBy,
          tabindex: attrs.disabled === true ? -1 : 0,
          onclick: (event: MouseEvent) => {
            // The row's own handler toggles; the box must not toggle twice.
            event.stopPropagation();
            toggle();
          },
          onkeydown: (event: KeyboardEvent) => {
            if (event.key !== ' ' && event.key !== 'Enter') return;
            event.preventDefault();
            toggle();
          },
        },
        m('span.fm-tick__mark'),
      ),
      attrs.label === undefined ? undefined : m('span.fm-tick__label', attrs.label),
    ],
  );
}
