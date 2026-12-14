import m, { type FactoryComponent } from 'mithril';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import type { Location, SemanticJsonlInspection, WorkspaceId } from '../../models';
import {
  assignRole,
  canIndex,
  isIndexableKey,
  JSONL_ROLES,
  type JsonlRole,
  type JsonlRoles,
  mappingFromRoles,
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
} as const satisfies Record<JsonlRole, string>;

function failure(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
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
  let loading = false;
  let adding = false;
  let error: string | undefined;

  async function load(attrs: JsonlIndexDialogAttrs, request: JsonlIndexRequest): Promise<void> {
    loading = true;
    error = undefined;
    inspection = undefined;
    try {
      inspection = await attrs.client.inspectSemanticJsonlFile({
        workspaceId: request.workspaceId,
        location: request.location,
      });
      roles = rolesFromMapping(inspection.suggestedMapping);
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
      );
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
                    count: [...roles.values()].filter((role) => role !== 'none').length,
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
                              ? m(
                                  'select.browser-default',
                                  {
                                    'aria-label': `${t('jsonlIndex', 'columnUse')}: ${key.key}`,
                                    value: roles.get(key.key) ?? 'none',
                                    onchange: (event: Event) => {
                                      roles = assignRole(
                                        roles,
                                        key.key,
                                        (event.currentTarget as HTMLSelectElement)
                                          .value as JsonlRole,
                                      );
                                    },
                                  },
                                  JSONL_ROLES.map((role) =>
                                    m(
                                      'option',
                                      {
                                        value: role,
                                        selected: (roles.get(key.key) ?? 'none') === role,
                                      },
                                      t('jsonlIndex', ROLE_LABELS[role]),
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
              ],
          error === undefined
            ? undefined
            : m('p.fm-semantic-library-error', { role: 'alert' }, error),
          m('.fm-jsonl-index-actions', [
            m(
              'button.fm-semantic-library-action',
              {
                type: 'button',
                disabled: adding || inspection === undefined || !canIndex(roles),
                onclick: () => void add(attrs, request),
              },
              t('jsonlIndex', 'add'),
            ),
            m(
              'button.fm-semantic-library-action',
              { type: 'button', onclick: attrs.onCancel },
              t('button', 'cancel'),
            ),
          ]),
        ]),
      });
    },
  };
};
