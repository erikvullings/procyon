import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { setLocale } from '../../i18n';
import { EMPTY_FACET_FILTER_DRAFT } from './facet-filters';
import { FacetFiltersView } from './facet-filters-view';

let root: HTMLElement;

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function input(selector: string, value: string): void {
  const field = root.querySelector<HTMLInputElement>(selector);
  if (field === null) throw new Error(`missing ${selector}`);
  field.value = value;
  field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  m.redraw.sync();
}

describe('FacetFiltersView', () => {
  it('applies date, source and numeric controls as typed filters', () => {
    const onApply = vi.fn();
    let draft = EMPTY_FACET_FILTER_DRAFT;
    m.mount(root, {
      view: () =>
        m(FacetFiltersView, {
          draft,
          onDraftChange: (next) => {
            draft = next;
          },
          onApply,
        }),
    });

    input('.fm-facet-filter-from', '2024-01-02');
    input('.fm-facet-filter-to', '2024-01-03');
    input('.fm-facet-filter-include', 'email, web');
    input('.fm-facet-filter-exclude', 'social');
    input('.fm-facet-filter-key', 'views');
    input('.fm-facet-filter-min', '10');
    input('.fm-facet-filter-max', '100');
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();

    expect(onApply).toHaveBeenCalledWith([
      {
        key: 'published_at',
        op: 'range',
        value: { min: Date.UTC(2024, 0, 2), max: Date.UTC(2024, 0, 3, 23, 59, 59, 999) },
      },
      { key: 'source', op: 'in', value: { include: ['email', 'web'], exclude: ['social'] } },
      { key: 'views', op: 'range', value: { min: 10, max: 100 } },
    ]);
  });

  it('shows validation instead of applying an incomplete numeric filter', () => {
    const onApply = vi.fn();
    let draft = EMPTY_FACET_FILTER_DRAFT;
    m.mount(root, {
      view: () =>
        m(FacetFiltersView, {
          draft,
          onDraftChange: (next) => {
            draft = next;
          },
          onApply,
        }),
    });
    input('.fm-facet-filter-min', '10');
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();
    m.redraw.sync();

    expect(onApply).not.toHaveBeenCalled();
    expect(root.querySelector('.fm-facet-filters-error')?.textContent).toBe(
      'Enter a numeric facet key.',
    );
  });

  it('clears the draft and the applied filters', () => {
    const onApply = vi.fn();
    let draft = EMPTY_FACET_FILTER_DRAFT;
    m.mount(root, {
      view: () =>
        m(FacetFiltersView, {
          draft,
          onDraftChange: (next) => {
            draft = next;
          },
          onApply,
        }),
    });
    input('.fm-facet-filter-include', 'email');
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-clear')?.click();
    m.redraw.sync();

    expect(onApply).toHaveBeenCalledWith([]);
    expect(root.querySelector<HTMLInputElement>('.fm-facet-filter-include')?.value).toBe('');
  });
});
