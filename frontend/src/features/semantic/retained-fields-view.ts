import m from 'mithril';
import { retainedFieldsOf } from './retained-fields';

/** The values kept beside a passage (channel, views, summary…); nothing when it has none. */
export function retainedFieldsView(provenance: string): m.Vnode | undefined {
  const fields = retainedFieldsOf(provenance);
  if (fields.length === 0) return undefined;
  return m(
    'dl.fm-retained-fields',
    fields.flatMap((field) => [m('dt', field.key), m('dd', field.value)]),
  );
}
