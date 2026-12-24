import m, { type FactoryComponent } from 'mithril';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import type { Location, SemanticJsonlInspection, WorkspaceId } from '../../models';
import {
  assignFacetType,
  assignRoles,
  automaticFacetTypeForRoles,
  canIndex,
  facetsFromMapping,
  isIndexableKey,
  JSONL_ROLES,
  type JsonlAutomaticFacet,
  type JsonlFacetType,
  type JsonlFacetTypes,
  type JsonlRole,
  type JsonlRoles,
  mappingFromRoles,
  mappingValidationError,
  rolesForKey,
  rolesFromMapping,
} from './jsonl-index';

/** The `.jsonl` file the user asked to add to the semantic index. */
export interface JsonlIndexRequest {
  readonly workspaceId: WorkspaceId;
  readonly location: Location;
  readonly name: string;
}

export interface JsonlIndexDialogAttrs {
  readonly request: JsonlIndexRequest | undefined;
  readonly client: FileManagerClient;
  /** Called once the file is enrolled; indexing then runs in the background. */
  readonly onAdded: (request: JsonlIndexRequest) => void;
  readonly onCancel: () => void;
}

const ROLE_LABELS = {
  none: 'roleNone',
  title: 'roleTitle',
  body: 'roleBody',
  source: 'roleSource',
  reference: 'roleReference',
  date: 'roleDate',
  extra: 'roleExtra',
  keep: 'roleKeep',
} as const satisfies Record<JsonlRole, string>;

const FACET_LABELS = {
  none: 'facetNone',
  date: 'facetDate',
  text: 'facetText',
  number: 'facetNumber',
  category: 'facetCategory',
  multiple: 'facetMultiple',
} as const satisfies Record<JsonlAutomaticFacet | 'none', string>;

const FACET_TYPES: readonly (JsonlAutomaticFacet | 'none')[] = [
  'multiple',
  'none',
  'date',
  'text',
  'number',
  'category',
];

function failure(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

function roleDescription(roles: JsonlRoles, key: string): string {
  return JSONL_ROLES.filter((role) => role !== 'none' && rolesForKey(roles, key).has(role))
    .map((role) => t('jsonlIndex', ROLE_LABELS[role]))
    .join(', ');
}

function automaticFacetForKey(roles: JsonlRoles, key: string): JsonlAutomaticFacet | undefined {
  return automaticFacetTypeForRoles(rolesForKey(roles, key));
}

/**
 * "Add to semantic index…" for one JSON Lines file (task 0455): shows the keys found at the start
 * of the file with an example value each, lets the user say which is the title, body, source,
 * reference and date and which extra keys to keep, then enrols that single file.
 */
export const JsonlIndexDialog: FactoryComponent<JsonlIndexDialogAttrs> = () => {
  let loadedFor: string | undefined;
  let inspection: SemanticJsonlInspection | undefined;
  let roles: JsonlRoles = new Map();
  let facetTypes: JsonlFacetTypes = new Map();
  let loading = false;
  let adding = false;
  let error: string | undefined;

  async function load(attrs: JsonlIndexDialogAttrs, request: JsonlIndexRequest): Promise<void> {
    loading = true;
    error = undefined;
    inspection = undefined;
    facetTypes = new Map();
    try {
      inspection = await attrs.client.inspectSemanticJsonlFile({
        workspaceId: request.workspaceId,
        location: request.location,
      });
      roles = rolesFromMapping(inspection.suggestedMapping);
      facetTypes = facetsFromMapping(inspection.suggestedMapping);
      if (inspection.recordsSampled === 0) error = t('jsonlIndex', 'noRecords');
    } catch (cause) {
      error = t('jsonlIndex', 'failed', { message: failure(cause) });
    } finally {
      loading = false;
      m.redraw();
    }
  }

  async function add(attrs: JsonlIndexDialogAttrs, request: JsonlIndexRequest): Promise<void> {
    if (inspection === undefined || !canIndex(roles)) return;
    adding = true;
    error = undefined;
    try {
      const mapping = mappingFromRoles(
        roles,
        inspection.keys.map((key) => key.key),
        facetTypes,
      );
      const validationError = mappingValidationError(mapping);
      if (validationError !== undefined) {
        error = validationError;
        return;
      }
      const preview = await attrs.client.previewSemanticEnrolment({
        workspaceId: request.workspaceId,
        location: request.location,
        recursive: false,
        jsonlMapping: mapping,
      });
      await attrs.client.confirmSemanticEnrolment({
        confirmationId: preview.confirmationId,
        policyRevision: preview.policyRevision,
        workspaceId: request.workspaceId,
        location: request.location,
      });
      attrs.onAdded(request);
    } catch (cause) {
      error = t('jsonlIndex', 'failed', { message: failure(cause) });
    } finally {
      adding = false;
      m.redraw();
    }
  }

  return {
    view: ({ attrs }) => {
      const request = attrs.request;
      if (request === undefined) {
        loadedFor = undefined;
        return m(LazyModalPanel, {
          title: t('jsonlIndex', 'title'),
          className: 'fm-dense-modal',
          isOpen: false,
          onToggle: () => undefined,
        });
      }
      if (loadedFor !== request.location.uri) {
        loadedFor = request.location.uri;
        void load(attrs, request);
      }
      const currentMapping =
        inspection === undefined
          ? undefined
          : mappingFromRoles(
              roles,
              inspection.keys.map((key) => key.key),
              facetTypes,
            );
      const currentMappingError =
        currentMapping === undefined ? undefined : mappingValidationError(currentMapping);
      const indexedCount = [...roles.values()].filter((assigned) =>
        [...assigned].some((role) => role !== 'keep'),
      ).length;
      const keptCount = [...roles.values()].filter((assigned) => assigned.has('keep')).length;
      return m(LazyModalPanel, {
        title: t('jsonlIndex', 'title'),
        className: 'fm-jsonl-index-modal',
        isOpen: true,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onCancel();
        },
        description: m('.fm-jsonl-index', [
          m('p.fm-semantic-library-location', request.name),
          m('p', t('jsonlIndex', 'explanation')),
          m(
            'p.fm-jsonl-index-note',
            t('jsonlIndex', 'chunkingNote', { none: t('jsonlIndex', 'roleNone') }),
          ),
          loading ? m('p', { role: 'status' }, t('jsonlIndex', 'reading')) : undefined,
          inspection === undefined || inspection.keys.length === 0
            ? undefined
            : [
                m(
                  'p.fm-jsonl-index-summary',
                  { role: 'status' },
                  t('jsonlIndex', 'indexedSummary', {
                    count: indexedCount,
                    kept: keptCount,
                    total: inspection.keys.length,
                  }),
                ),
                m(
                  'p.fm-jsonl-index-sampled',
                  t('jsonlIndex', 'sampled', { count: inspection.recordsSampled }),
                ),
                m('.fm-jsonl-index-keys', [
                  m('table', [
                    m(
                      'thead',
                      m('tr', [
                        m('th', t('jsonlIndex', 'columnKey')),
                        m('th', t('jsonlIndex', 'columnExample')),
                        m('th', t('jsonlIndex', 'columnUse')),
                        m('th', t('jsonlIndex', 'columnFacet')),
                      ]),
                    ),
                    m(
                      'tbody',
                      inspection.keys.map((key) =>
                        m('tr', { key: key.key }, [
                          m('td.fm-jsonl-index-key', key.key),
                          m(
                            'td.fm-jsonl-index-sample',
                            { title: key.sample },
                            isIndexableKey(key) ? key.sample : t('jsonlIndex', 'binary'),
                          ),
                          m(
                            'td',
                            isIndexableKey(key)
                              ? [
                                  m(
                                    'select.browser-default',
                                    {
                                      'aria-label': `${t('jsonlIndex', 'columnUse')}: ${key.key}`,
                                      multiple: true,
                                      onchange: (event: Event) => {
                                        const selected = Array.from(
                                          (event.currentTarget as HTMLSelectElement)
                                            .selectedOptions,
                                          (option) => option.value as JsonlRole,
                                        );
                                        roles = assignRoles(roles, key.key, selected);
                                      },
                                    },
                                    JSONL_ROLES.map((role) =>
                                      m(
                                        'option',
                                        {
                                          value: role,
                                          selected:
                                            role === 'none'
                                              ? rolesForKey(roles, key.key).size === 0
                                              : rolesForKey(roles, key.key).has(role),
                                        },
                                        t('jsonlIndex', ROLE_LABELS[role]),
                                      ),
                                    ),
                                  ),
                                  rolesForKey(roles, key.key).size > 1
                                    ? m(
                                        'small.fm-jsonl-index-overlaps',
                                        roleDescription(roles, key.key),
                                      )
                                    : undefined,
                                ]
                              : undefined,
                          ),
                          m(
                            'td',
                            isIndexableKey(key)
                              ? m(
                                  'select.browser-default',
                                  {
                                    'aria-label': `${t('jsonlIndex', 'columnFacet')}: ${key.key}`,
                                    disabled: automaticFacetForKey(roles, key.key) === 'multiple',
                                    value:
                                      facetTypes.get(key.key) ??
                                      automaticFacetForKey(roles, key.key) ??
                                      'none',
                                    onchange: (event: Event) => {
                                      facetTypes = assignFacetType(
                                        facetTypes,
                                        key.key,
                                        (event.currentTarget as HTMLSelectElement).value as
                                          | JsonlFacetType
                                          | 'none',
                                      );
                                    },
                                  },
                                  FACET_TYPES.filter((type) => {
                                    const automatic = automaticFacetForKey(roles, key.key);
                                    if (automatic === 'multiple') return type === 'multiple';
                                    return (
                                      type !== 'multiple' &&
                                      (type !== 'none' || automatic === undefined)
                                    );
                                  }).map((type) =>
                                    m(
                                      'option',
                                      {
                                        value: type,
                                        selected:
                                          (facetTypes.get(key.key) ??
                                            automaticFacetForKey(roles, key.key) ??
                                            'none') === type,
                                      },
                                      t('jsonlIndex', FACET_LABELS[type]),
                                    ),
                                  ),
                                )
                              : undefined,
                          ),
                        ]),
                      ),
                    ),
                  ]),
                ]),
                canIndex(roles)
                  ? undefined
                  : m('p.fm-field-error', { role: 'alert' }, t('jsonlIndex', 'needTitleOrBody')),
                currentMappingError === undefined
                  ? undefined
                  : m('p.fm-field-error', { role: 'alert' }, currentMappingError),
              ],
          error === undefined
            ? undefined
            : m('p.fm-semantic-library-error', { role: 'alert' }, error),
        ]),
        buttons: [
          { label: t('button', 'cancel'), onclick: attrs.onCancel },
          {
            label: t('jsonlIndex', 'add'),
            disabled:
              adding ||
              inspection === undefined ||
              !canIndex(roles) ||
              currentMappingError !== undefined,
            onclick: () => void add(attrs, request),
          },
        ],
      });
    },
  };
};
