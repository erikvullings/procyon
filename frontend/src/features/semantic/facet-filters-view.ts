import m, { type FactoryComponent, type Vnode } from 'mithril';
import { t } from '../../i18n';
import {
  EMPTY_FACET_FILTER_DRAFT,
  type FacetFilter,
  type FacetFilterDraft,
  type FacetFilterError,
  facetFiltersFromDraft,
} from './facet-filters';

export interface FacetFiltersViewAttrs {
  readonly onApply: (filters: FacetFilter[]) => void;
  readonly draft: FacetFilterDraft;
  readonly onDraftChange: (draft: FacetFilterDraft) => void;
  readonly busy?: boolean;
}

function errorText(error: FacetFilterError): string {
  switch (error) {
    case 'invalidDate':
      return t('themes', 'facetInvalidDate');
    case 'dateOrder':
      return t('themes', 'facetDateOrder');
    case 'numericKeyRequired':
      return t('themes', 'facetNumericKeyRequired');
    case 'invalidNumber':
      return t('themes', 'facetInvalidNumber');
    case 'numericOrder':
      return t('themes', 'facetNumericOrder');
  }
}

/** Shared record-facet controls for discovered and vocabulary themes. */
export const FacetFiltersView: FactoryComponent<FacetFiltersViewAttrs> = () => {
  let error: FacetFilterError | undefined;

  function update(attrs: FacetFiltersViewAttrs, key: keyof FacetFilterDraft, value: string): void {
    attrs.onDraftChange({ ...attrs.draft, [key]: value });
    error = undefined;
  }

  function field(label: string, className: string, input: Vnode): Vnode {
    return m(`label.fm-facet-filter-field.fm-facet-filter-field-${className}`, [
      m('span', label),
      input,
    ]);
  }

  function textInput(
    className: string,
    value: string,
    disabled: boolean,
    oninput: (value: string) => void,
    type: 'text' | 'date' | 'number' = 'text',
  ): Vnode {
    return m(`input.browser-default.${className}`, {
      type,
      ...(type === 'number' ? { step: 'any' } : {}),
      value,
      disabled,
      oninput: (event: InputEvent) => oninput((event.currentTarget as HTMLInputElement).value),
    });
  }

  return {
    view: ({ attrs }) => {
      const draft = attrs.draft;
      const disabled = attrs.busy ?? false;
      const apply = (): void => {
        const result = facetFiltersFromDraft(draft);
        if (!result.ok) {
          error = result.error;
          return;
        }
        error = undefined;
        attrs.onApply(result.filters);
      };
      return m('.fm-facet-filters', [
        m('.fm-facet-filters-dates', [
          field(
            t('themes', 'facetDateFrom'),
            'fm-facet-filter-from',
            textInput(
              'fm-facet-filter-from',
              draft.fromDate,
              disabled,
              (value) => update(attrs, 'fromDate', value),
              'date',
            ),
          ),
          field(
            t('themes', 'facetDateTo'),
            'fm-facet-filter-to',
            textInput(
              'fm-facet-filter-to',
              draft.toDate,
              disabled,
              (value) => update(attrs, 'toDate', value),
              'date',
            ),
          ),
        ]),
        m('.fm-facet-filters-sources', [
          field(
            t('themes', 'facetIncludeSources'),
            'fm-facet-filter-include',
            textInput('fm-facet-filter-include', draft.includeSources, disabled, (value) =>
              update(attrs, 'includeSources', value),
            ),
          ),
          field(
            t('themes', 'facetExcludeSources'),
            'fm-facet-filter-exclude',
            textInput('fm-facet-filter-exclude', draft.excludeSources, disabled, (value) =>
              update(attrs, 'excludeSources', value),
            ),
          ),
          m('small.fm-themes-muted', t('themes', 'facetSourceHint')),
        ]),
        m('.fm-facet-filters-numeric', [
          field(
            t('themes', 'facetNumericKey'),
            'fm-facet-filter-key',
            textInput('fm-facet-filter-key', draft.numericKey, disabled, (value) =>
              update(attrs, 'numericKey', value),
            ),
          ),
          field(
            t('themes', 'facetMinimum'),
            'fm-facet-filter-min',
            textInput(
              'fm-facet-filter-min',
              draft.minimum,
              disabled,
              (value) => update(attrs, 'minimum', value),
              'number',
            ),
          ),
          field(
            t('themes', 'facetMaximum'),
            'fm-facet-filter-max',
            textInput(
              'fm-facet-filter-max',
              draft.maximum,
              disabled,
              (value) => update(attrs, 'maximum', value),
              'number',
            ),
          ),
        ]),
        m('.fm-facet-filters-actions', [
          m(
            'button.btn.fm-facet-filters-apply',
            { type: 'button', disabled, onclick: apply },
            t('themes', 'facetApply'),
          ),
          m(
            'button.btn-flat.fm-facet-filters-clear',
            {
              type: 'button',
              disabled,
              onclick: () => {
                attrs.onDraftChange(EMPTY_FACET_FILTER_DRAFT);
                error = undefined;
                attrs.onApply([]);
              },
            },
            t('themes', 'facetClear'),
          ),
        ]),
        error === undefined
          ? undefined
          : m('p.fm-facet-filters-error.fm-themes-error', { role: 'alert' }, errorText(error)),
      ]);
    },
  };
};
