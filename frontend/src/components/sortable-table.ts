/**
 * A plain sortable table: the keyboard and screen-reader alternative to the app's maps (task 0530).
 * Paged, so thousands of map points never become thousands of rows.
 */
import m, { type FactoryComponent } from 'mithril';

import { t } from '../i18n';
import './sortable-table.css';

export interface SortableColumn<Row> {
  readonly id: string;
  readonly label: string;
  /** What the column sorts by; rows without a value come last. */
  readonly value: (row: Row) => string | number | undefined;
  /** How a value is shown, when not as it sorts. */
  readonly text?: (row: Row) => string;
}

export interface SortableTableAttrs<Row> {
  readonly caption: string;
  /** The first column names the row. */
  readonly columns: readonly SortableColumn<Row>[];
  readonly rows: readonly Row[];
  readonly rowKey: (row: Row) => string;
  readonly onActivate?: (row: Row) => void;
}

export const SORTABLE_PAGE_SIZE = 100;

type Direction = 'ascending' | 'descending';

export function createSortableTable<Row>(): FactoryComponent<SortableTableAttrs<Row>> {
  return () => {
    let sortedBy: { readonly id: string; readonly direction: Direction } | undefined;
    let page = 0;
    let cache: { rows: readonly Row[]; by: typeof sortedBy; sorted: readonly Row[] } | undefined;

    function sorted(attrs: SortableTableAttrs<Row>): readonly Row[] {
      if (cache?.rows === attrs.rows && cache.by === sortedBy) return cache.sorted;
      const column = attrs.columns.find((candidate) => candidate.id === sortedBy?.id);
      let result = attrs.rows;
      if (column !== undefined) {
        const sign = sortedBy?.direction === 'descending' ? -1 : 1;
        result = [...attrs.rows].sort((left, right) => {
          const a = column.value(left);
          const b = column.value(right);
          if (a === undefined || b === undefined) {
            return Number(a === undefined) - Number(b === undefined);
          }
          if (typeof a === 'number' && typeof b === 'number') return sign * (a - b);
          return sign * String(a).localeCompare(String(b), undefined, { numeric: true });
        });
      }
      cache = { rows: attrs.rows, by: sortedBy, sorted: result };
      return result;
    }

    function sortBy(id: string): void {
      const reverse = sortedBy?.id === id && sortedBy.direction === 'ascending';
      sortedBy = { id, direction: reverse ? 'descending' : 'ascending' };
      page = 0;
    }

    function cell(column: SortableColumn<Row>, row: Row): string {
      return column.text?.(row) ?? String(column.value(row) ?? '');
    }

    function pager(pages: number): m.Children {
      if (pages <= 1) return undefined;
      // `aria-disabled` rather than `disabled`: a focused button that is disabled drops the focus.
      const step = (label: string, target: number) => {
        const unavailable = target < 0 || target >= pages;
        return m(
          'button.btn-flat',
          {
            type: 'button',
            'aria-disabled': String(unavailable),
            onclick: () => {
              if (!unavailable) page = target;
            },
          },
          label,
        );
      };
      return m('.fm-sortable-pages', [
        step(t('a11y', 'previousPage'), page - 1),
        m('span', { role: 'status' }, t('a11y', 'pageStatus', { page: page + 1, pages })),
        step(t('a11y', 'nextPage'), page + 1),
      ]);
    }

    return {
      view: ({ attrs }) => {
        const rows = sorted(attrs);
        const pages = Math.max(1, Math.ceil(rows.length / SORTABLE_PAGE_SIZE));
        page = Math.min(page, pages - 1);
        const shown = rows.slice(page * SORTABLE_PAGE_SIZE, (page + 1) * SORTABLE_PAGE_SIZE);
        const [first, ...others] = attrs.columns;
        return m('.fm-sortable', [
          m('table.fm-sortable-table', [
            m('caption', attrs.caption),
            m(
              'thead',
              m(
                'tr',
                attrs.columns.map((column) =>
                  m(
                    'th',
                    {
                      scope: 'col',
                      'aria-sort': sortedBy?.id === column.id ? sortedBy.direction : 'none',
                    },
                    m('button', { type: 'button', onclick: () => sortBy(column.id) }, column.label),
                  ),
                ),
              ),
            ),
            m(
              'tbody',
              shown.map((row) =>
                m('tr', { key: attrs.rowKey(row) }, [
                  first === undefined
                    ? undefined
                    : m(
                        'th',
                        { scope: 'row' },
                        attrs.onActivate === undefined
                          ? cell(first, row)
                          : m(
                              'button',
                              { type: 'button', onclick: () => attrs.onActivate?.(row) },
                              cell(first, row),
                            ),
                      ),
                  ...others.map((column) => m('td', cell(column, row))),
                ]),
              ),
            ),
          ]),
          pager(pages),
        ]);
      },
    };
  };
}
