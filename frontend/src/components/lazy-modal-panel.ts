import m, { type Component } from 'mithril';
import { type ModalAttrs, ModalPanel } from 'mithril-materialized';

/**
 * Drop-in `ModalPanel` that is only mounted while open. A closed dialog costs no DOM nodes and no
 * view diffing; `isOpen: undefined` keeps ModalPanel's own `defaultOpen` behaviour (always mounted).
 */
export const LazyModalPanel: Component<ModalAttrs> = {
  view: ({ attrs }) => (attrs.isOpen === false ? null : m(ModalPanel, attrs)),
};
