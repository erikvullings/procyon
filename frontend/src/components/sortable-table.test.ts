import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { setLocale } from '../i18n';
import { createSortableTable, type SortableColumn } from './sortable-table';

interface Row {
  readonly name: string;
  readonly size: number | undefined;
}

const Table = createSortableTable<Row>();
const columns: readonly SortableColumn<Row>[] = [
  { id: 'name', label: 'Name', value: (row) => row.name },
  { id: 'size', label: 'Size', value: (row) => row.size },
];

let root: HTMLElement;

function mount(rows: readonly Row[], onActivate?: (row: Row) => void): void {
  m.mount(root, {
    view: () =>
      m(Table, {
        caption: 'Things',
        columns,
        rows,
        rowKey: (row) => row.name,
        ...(onActivate === undefined ? {} : { onActivate }),
      }),
  });
}

const names = (): (string | null)[] =>
  [...root.querySelectorAll('tbody th')].map((cell) => cell.textContent);
const header = (label: string): HTMLButtonElement =>
  [...root.querySelectorAll<HTMLButtonElement>('thead button')].find(
    (button) => button.textContent === label,
  ) as HTMLButtonElement;
const sort = (label: string): void => {
  header(label).click();
  m.redraw.sync();
};

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('sortable table', () => {
  const rows: readonly Row[] = [
    { name: 'b10', size: 1 },
    { name: 'a', size: undefined },
    { name: 'b9', size: 5 },
  ];

  it('is a captioned table with a header per column and a row header per row', () => {
    mount(rows);
    expect(root.querySelector('caption')?.textContent).toBe('Things');
    expect(root.querySelectorAll('thead th[scope="col"]')).toHaveLength(2);
    expect(root.querySelectorAll('tbody th[scope="row"]')).toHaveLength(3);
    expect(names()).toEqual(['b10', 'a', 'b9']);
  });

  it('sorts by a column, numbers in names as numbers, and reverses on a second press', () => {
    mount(rows);
    sort('Name');
    expect(names()).toEqual(['a', 'b9', 'b10']);
    expect(header('Name').closest('th')?.getAttribute('aria-sort')).toBe('ascending');
    sort('Name');
    expect(names()).toEqual(['b10', 'b9', 'a']);
    expect(header('Name').closest('th')?.getAttribute('aria-sort')).toBe('descending');
  });

  it('keeps rows without a value last in both directions', () => {
    mount(rows);
    sort('Size');
    expect(names()).toEqual(['b10', 'b9', 'a']);
    sort('Size');
    expect(names()).toEqual(['b9', 'b10', 'a']);
  });

  it('activates a row with a button named after it', () => {
    const onActivate = vi.fn();
    mount(rows, onActivate);
    root.querySelector<HTMLButtonElement>('tbody th button')?.click();
    expect(onActivate).toHaveBeenCalledWith(rows[0]);
  });

  it('draws a page at a time', () => {
    mount(Array.from({ length: 250 }, (_, index) => ({ name: `n${index}`, size: index })));
    expect(names()).toHaveLength(100);
    const [previous, next] = root.querySelectorAll<HTMLButtonElement>('.fm-sortable-pages button');
    // Not `disabled`: a focused button that becomes disabled drops the focus.
    expect(previous?.getAttribute('aria-disabled')).toBe('true');
    expect(previous?.disabled).toBe(false);
    previous?.click();
    m.redraw.sync();
    expect(names()[0]).toBe('n0');
    next?.click();
    m.redraw.sync();
    next?.click();
    m.redraw.sync();
    expect(names()).toHaveLength(50);
    expect(next?.getAttribute('aria-disabled')).toBe('true');
    next?.click();
    m.redraw.sync();
    expect(names()).toHaveLength(50);
    expect(root.querySelector('.fm-sortable-pages [role="status"]')?.textContent).toBe(
      'Page 3 of 3',
    );
    sort('Name');
    expect(names()).toHaveLength(100);
  });
});
