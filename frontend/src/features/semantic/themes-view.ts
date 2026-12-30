import m, { type FactoryComponent, type Vnode, type VnodeDOM } from 'mithril';
import {
  Button,
  FlatButton,
  IconButton,
  RadioButtons,
  Select,
  Skeleton,
  TextInput,
} from 'mithril-materialized';
import type { PhotosClient } from '../../api/client/photos-client';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { createSortableTable } from '../../components/sortable-table';
import {
  chevronDownIcon,
  chevronUpIcon,
  downloadIcon,
  folderOpenIcon,
} from '../../components/tabler-icons';
import { tickBox } from '../../components/tick-box';
import { tooltip } from '../../components/tooltip';
import { type MapOrList, viewToggle } from '../../components/view-toggle';
import { t } from '../../i18n';
import type {
  CorpusThemeExportFormat,
  CorpusThemeStatus,
  CorpusThemes,
  CorpusThemesResponse,
  KnowledgeRoot,
  Location,
  RagScope,
  ThemeMapPoint,
  ThemePassage,
} from '../../models';
import { safeMarkdownHtml } from '../editor/markdown-preview';
import { newTabButton } from '../panes/tab-strip';
import type { ClusterOperations } from '../photos/photo-cluster-apply';
import { PhotoClusterController } from '../photos/photo-cluster-controller';
import { PhotoClusterBody } from '../photos/photo-cluster-dialog';
import { CasePanel } from './case-panel';
import { createCases, type PinContext } from './cases';
import type { PassageExplanation } from './concept-records';
import {
  EMPTY_FACET_FILTER_DRAFT,
  type FacetFilter,
  type FacetFilterDraft,
  withFacetFilters,
} from './facet-filters';
import { FacetFiltersView } from './facet-filters-view';
import { knowledgeProvenanceLabel } from './knowledge-evidence-view';
import type { LabellingJobs } from './labelling-jobs';
import { highlightHtml, plainText } from './passage-highlight';
import { retainedFieldsView } from './retained-fields-view';
import { type ClusterSelection, createScatter } from './scatter';
import { stanceVerdictRow } from './stance';
import { ThemeGapsPanel } from './theme-gaps';
import {
  cleanTitle,
  decodeEntities,
  exportFileName,
  folderIsEnrolled,
  folderName,
  isThemesStale,
  NO_THEME_COLOUR,
  percentText,
  reflowPassage,
  scopeForRoots,
  themeColour,
  themeExportLabels,
  themeKeywordLabel,
  themesAreStale,
  topDocumentsForTheme,
  usableKeywords,
  validRootSelection,
} from './themes-model';
import { type PassageDecisionContext, VocabularyThemesPanel } from './vocabulary-themes-view';

const Scatter = createScatter<ThemeMapPoint>();
const PointTable = createSortableTable<ThemeMapPoint>();

/** What the theme view needs to show the photos of a folder as clusters on the same map. */
export interface ThemesPhotosAttrs {
  readonly client: Pick<PhotosClient, 'selectPhotosBySource' | 'getPhotoClusters'>;
  readonly thumbnails: Pick<WorkspaceClient, 'getThumbnail'>;
  /** The folder the themes were opened from; its indexed photos, subfolders included, are grouped. */
  readonly folder: Location;
  /** Lets the person turn the groups into folders; without it that action is not offered. */
  readonly ops?: () => ClusterOperations;
}

export interface ThemesViewAttrs {
  readonly client: SemanticClient;
  /** Photos of the opened folder: shown as clusters when it holds no documents, or on request. */
  readonly photos?: ThemesPhotosAttrs;
  /** Scopes offered to analyse, widest first; the backend re-authorizes each request. */
  readonly scopes: readonly RagScope[];
  /** Opens the source of a passage, at its line when the provenance has one. A click on a
   * map point calls this directly; hovering only shows the passage. */
  readonly onOpenPassage: (passage: ThemePassage) => void | Promise<void>;
  /** Starts a search limited to the given authorized sources, about the given subject. */
  readonly onSearchSources: (sourceIds: readonly string[], subject: string) => void;
  /** Smallest share of a document's passages for it to be listed under a theme (default 5%). */
  readonly minDocumentShare?: number;
  /** Remembered indexed roots to analyse (global setting); empty or absent means all of them. */
  readonly selectedRootIds?: readonly string[];
  /** Remembers the chosen roots; called with `[]` when every root is chosen. */
  readonly onSelectRoots?: (rootIds: readonly string[]) => void;
  /** Folder an export is saved in (the active pane's folder). Without it, export is not offered. */
  readonly exportFolder?: Location;
  /** Told after a successful export, with the saved file's name. */
  readonly onExported?: (fileName: string) => void;
  /** Opens a new tab beside this one; the breadcrumb bar offers the button when given. */
  readonly onNewTab?: () => void;
  /** The host's background labelling jobs, shared with the operation centre. */
  readonly labellingJobs?: LabellingJobs;
}

const EXPORT_FORMATS: readonly {
  readonly format: CorpusThemeExportFormat;
  readonly label:
    | 'exportFormatMarkdown'
    | 'exportFormatDocx'
    | 'exportFormatSkosTurtle'
    | 'exportFormatSkosRdfXml'
    | 'exportFormatSkosJsonLd';
}[] = [
  { format: 'markdown', label: 'exportFormatMarkdown' },
  { format: 'docx', label: 'exportFormatDocx' },
  { format: 'skosTurtle', label: 'exportFormatSkosTurtle' },
  { format: 'skosRdfXml', label: 'exportFormatSkosRdfXml' },
  { format: 'skosJsonLd', label: 'exportFormatSkosJsonLd' },
];

/** The views the status bar toggles between; the map is the reason the pane was opened. */
const isSkos = (format: CorpusThemeExportFormat): boolean => format.startsWith('skos');

/** Selection in the list or on the map; `null` is the "no theme" bucket. */
type Selection = ClusterSelection;

const STATUS_POLL_MS = 15_000;
/** Documents listed for a theme: at most this many, each with at least `minDocumentShare`. */
const TOP_DOCUMENTS = 10;
const DEFAULT_MIN_DOCUMENT_SHARE = 0.05;

function errorMessage(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.length > 0) return error.message;
  if (
    typeof error === 'object' &&
    error !== null &&
    'message' in error &&
    typeof error.message === 'string' &&
    error.message.length > 0
  ) {
    return error.message;
  }
  return fallback;
}

/** Readable tail of a SKOS concept identifier (`…/concept/wind-energy` -> `wind energy`). */
function conceptLabel(conceptId: string): string {
  const tail = conceptId.split(/[/#]/).filter(Boolean).at(-1) ?? conceptId;
  let decoded = tail;
  try {
    decoded = decodeURIComponent(tail);
  } catch {
    // Keep the raw segment when it is not URI encoded.
  }
  return decoded.replace(/[_-]+/g, ' ').trim() || conceptId;
}

/** A document row opened like a passage: the host only needs its source and title. */
function documentAsPassage(document: {
  readonly sourceId: string;
  readonly title: string;
}): ThemePassage {
  return {
    chunkId: '',
    excerpt: '',
    provenance: '',
    sectionPath: [],
    sourceId: document.sourceId,
    sourcePosition: 0,
    title: document.title,
  };
}

/**
 * What names a passage: a JSON Lines record carries its own title (the first heading), which
 * tells records apart; every other passage, and a record without a title, is named by its file.
 */
function passageTitle(passage: ThemePassage): string {
  const recordTitle = passage.sectionPath[0];
  if (recordTitle !== undefined && recordTitle.length > 0 && /"line"\s*:/.test(passage.provenance))
    return cleanTitle(recordTitle);
  return passage.title.length > 0 ? cleanTitle(passage.title) : t('themes', 'untitled');
}

interface PassageAttrs {
  readonly passage: ThemePassage;
  readonly attrs: ThemesViewAttrs;
  readonly failed: (message: string) => void;
  readonly decision?: PassageDecisionContext | undefined;
  readonly explanation?: PassageExplanation | undefined;
  readonly onPin?: ((passage: ThemePassage, context?: PinContext) => void) | undefined;
}

/**
 * One passage: the source link and an expand toggle share the head line, and the text is
 * clamped to a few lines. The toggle only appears when the clamp actually hides text.
 */
function renderedPassage(text: string): string {
  return safeMarkdownHtml(reflowPassage(decodeEntities(text, true)));
}

const PassageItem: FactoryComponent<PassageAttrs> = () => {
  let expanded = false;
  let overflowing = false;
  let reassigning = false;
  let excerpt: HTMLElement | undefined;
  const measure = (): void => {
    if (excerpt === undefined || expanded) return;
    const next = excerpt.scrollHeight > excerpt.clientHeight + 1;
    if (next !== overflowing) {
      overflowing = next;
      m.redraw();
    }
  };
  return {
    oncreate: measure,
    onupdate: measure,
    view: ({ attrs: { passage, attrs, failed, decision, explanation, onPin } }) => {
      const location = knowledgeProvenanceLabel(passage.provenance);
      const fields = retainedFieldsView(passage.provenance);
      const title = passageTitle(passage);
      const toggleLabel = t('themes', expanded ? 'showLess' : 'showMore');
      return m('.fm-themes-passage-item', [
        m('.fm-themes-passage-head', [
          m('.fm-themes-passage-title', [
            m(
              'a.fm-themes-source',
              {
                href: '#',
                title: t('themes', 'openSource'),
                onclick: (event: MouseEvent) => {
                  event.preventDefault();
                  void Promise.resolve(attrs.onOpenPassage(passage)).catch((cause: unknown) =>
                    failed(errorMessage(cause, t('themes', 'openSourceFailed'))),
                  );
                },
              },
              title,
            ),
            location.length > 0 ? m('span.fm-themes-muted', ` · ${location}`) : undefined,
          ]),
          onPin === undefined
            ? undefined
            : m(
                'button.btn-flat.fm-pin',
                {
                  type: 'button',
                  title: t('themes', 'casePinTitle'),
                  onclick: () => onPin(passage),
                },
                t('themes', 'casePin'),
              ),
          overflowing || expanded
            ? m(
                'button.fm-themes-expand',
                {
                  type: 'button',
                  title: toggleLabel,
                  'aria-label': toggleLabel,
                  'aria-expanded': String(expanded),
                  onclick: () => {
                    expanded = !expanded;
                  },
                },
                [
                  m('span', toggleLabel),
                  expanded ? chevronUpIcon({ size: 14 }) : chevronDownIcon({ size: 14 }),
                ],
              )
            : undefined,
        ]),
        m('.fm-themes-excerpt', {
          class: expanded ? '' : 'is-clamped',
          oncreate: (vnode: VnodeDOM) => {
            excerpt = vnode.dom as HTMLElement;
          },
          // Sanitized by `safeMarkdownHtml` (DOMPurify), like the Markdown file preview.
          innerHTML: highlightHtml(renderedPassage(passage.excerpt), {
            ...explanation?.highlight,
            // The sentence as it reads once rendered, so markdown in it does not hide it.
            ...(explanation?.highlight.sentence === undefined
              ? {}
              : { sentence: plainText(renderedPassage(explanation.highlight.sentence)) }),
          }),
        }),
        explanation?.time === undefined
          ? undefined
          : m(
              'p.fm-record-time',
              explanation.time.href === undefined
                ? explanation.time.label
                : m(
                    'a',
                    { href: explanation.time.href, target: '_blank', rel: 'noopener noreferrer' },
                    `▶ ${explanation.time.label}`,
                  ),
            ),
        explanation === undefined ? undefined : m('p.fm-themes-muted', explanation.why),
        // Fields kept for every record (channel, subscriber count…) are the same across a file,
        // so they follow the text and stay folded until asked for.
        fields === undefined
          ? undefined
          : m('details.fm-themes-fields', [m('summary', t('themes', 'recordFields')), fields]),
        decision?.stance == null || decision.onOverrule === undefined
          ? undefined
          : stanceVerdictRow(decision.stance, decision.busy === true, decision.onOverrule),
        decision === undefined || decision.chunkHash.length === 0
          ? undefined
          : m('.fm-passage-decision', [
              decision.decision == null
                ? undefined
                : m(
                    'span.fm-themes-muted.fm-passage-decision-mark',
                    t(
                      'themes',
                      decision.decision === 'confirm'
                        ? 'decisionConfirmMark'
                        : decision.decision === 'reject'
                          ? 'decisionRejectMark'
                          : 'decisionReassignMark',
                    ),
                  ),
              m(
                'button.btn-flat',
                {
                  type: 'button',
                  disabled: decision.busy,
                  'data-decision-confirm': '',
                  onclick: () => decision.onDecision('confirm'),
                },
                t('themes', 'decisionConfirm'),
              ),
              m(
                'button.btn-flat',
                {
                  type: 'button',
                  disabled: decision.busy,
                  'data-decision-reject': '',
                  onclick: () => decision.onDecision('reject'),
                },
                t('themes', 'decisionReject'),
              ),
              m(
                'button.btn-flat',
                {
                  type: 'button',
                  disabled: decision.busy,
                  'data-decision-reassign': '',
                  'aria-expanded': String(reassigning),
                  onclick: () => {
                    reassigning = !reassigning;
                  },
                },
                t('themes', 'decisionReassign'),
              ),
              !reassigning
                ? undefined
                : m(
                    'select.fm-passage-reassign',
                    {
                      'aria-label': t('themes', 'decisionPickConcept'),
                      onchange: (event: Event) => {
                        const target = (event.target as HTMLSelectElement).value;
                        reassigning = false;
                        if (target.length > 0) decision.onDecision('reassign', target);
                      },
                    },
                    [
                      m('option', { value: '' }, t('themes', 'decisionPickConcept')),
                      ...decision.concepts
                        .filter(({ conceptUri }) => conceptUri !== decision.conceptUri)
                        .map(({ conceptUri, label }) => m('option', { value: conceptUri }, label)),
                    ],
                  ),
            ]),
      ]);
    },
  };
};

function passageRow(
  passage: ThemePassage,
  attrs: ThemesViewAttrs,
  failed: (message: string) => void,
  decision?: PassageDecisionContext,
  explanation?: PassageExplanation,
  onPin?: (passage: ThemePassage, context?: PinContext) => void,
): Vnode {
  const context: PinContext | undefined =
    decision === undefined
      ? explanation?.pin
      : { vocabularyId: decision.vocabularyId, conceptUri: decision.conceptUri };
  const pin = onPin === undefined ? undefined : () => onPin(passage, context);
  return m(
    'li.fm-themes-passage',
    {
      key: passage.chunkId,
      // `p` pins the focused passage; typing in one of its fields does not.
      onkeydown: (event: KeyboardEvent) => {
        if (event.key !== 'p' || event.ctrlKey || event.metaKey || event.altKey) return;
        const target = event.target as HTMLElement;
        if (target.closest('input, textarea, select') !== null || pin === undefined) return;
        event.preventDefault();
        pin();
      },
      ...(decision === undefined || decision.chunkHash.length === 0
        ? {}
        : {
            tabindex: 0,
            'data-chunk-hash': decision.chunkHash,
            'data-concept-uri': decision.conceptUri,
          }),
    },
    m(PassageItem, { passage, attrs, failed, decision, explanation, onPin: pin }),
  );
}

const ScopeRadios = RadioButtons<number>();
const ExportScopeRadios = RadioButtons<'all' | 'selected'>();
const FormatSelect = Select<CorpusThemeExportFormat>();

/** Corpus themes as a full pane view (map, theme list, details), like disk usage. */
export const ThemesView: FactoryComponent<ThemesViewAttrs> = () => {
  let cases: ReturnType<typeof createCases> | undefined;

  const casesFor = (attrs: ThemesViewAttrs) => (cases ??= createCases(() => attrs.client));

  const pinner =
    (attrs: ThemesViewAttrs) =>
    (passage: ThemePassage, context?: PinContext): void => {
      const workspaceId = activeScope()?.workspaceId;
      if (workspaceId !== undefined) void casesFor(attrs).pin(workspaceId, passage, context);
    };
  let busy = false;
  let error: string | undefined;
  let response: CorpusThemesResponse | undefined;
  let appliedFilters: FacetFilter[] = [];
  let filterDraft: FacetFilterDraft = EMPTY_FACET_FILTER_DRAFT;
  let status: CorpusThemeStatus | undefined;
  let selected: Selection;
  let selectedPoint: ThemeMapPoint | undefined;
  let hovered: ThemeMapPoint | undefined;
  let mapAs: MapOrList = 'map';
  let poll: ReturnType<typeof setInterval> | undefined;
  let generation = 0;
  let scopeIndex = 0;
  let visibleScopes: readonly RagScope[] = [];
  let roots: readonly KnowledgeRoot[] = [];
  /** Roots the shown themes were computed for, and the checkboxes' not yet applied state. */
  let appliedRoots: readonly string[] = [];
  let draftRoots: readonly string[] = [];
  let mode: 'clusters' | 'vocabulary' = 'clusters';
  let dialog: 'folders' | 'export' | undefined;
  let exportFormat: CorpusThemeExportFormat = 'markdown';
  let exportOnlySelected = false;
  let includePassages = false;
  let includeDocuments = false;
  let baseUri = '';
  let exporting = false;
  let exportGeneration = 0;
  let exportResult: { readonly ok: boolean; readonly text: string } | undefined;
  /** The folder's photo clusters, shown instead of the document themes while `showPhotos`. */
  let photoController: PhotoClusterController | undefined;
  let photoCount = 0;
  let showPhotos = false;

  function baseScope(): RagScope | undefined {
    return visibleScopes[Math.min(scopeIndex, visibleScopes.length - 1)];
  }

  /** A scope's name, with the folder it is about when there is one. */
  function scopeText(scope: RagScope): string {
    return scope.kind === 'currentFolder' && scope.folder != null
      ? `${scope.label}: ${folderName(scope.folder.uri)}`
      : scope.label;
  }

  /** The library scope narrows to the chosen roots; other scopes are used as offered. */
  function activeScope(): RagScope | undefined {
    const base = baseScope();
    if (base === undefined || base.kind !== 'entireLibrary') return base;
    return scopeForRoots(base, appliedRoots, roots, t('themes', 'scopeSelectedFolders'));
  }

  /** The indexed roots, without which a folder scope cannot be vouched for. */
  async function loadRoots(attrs: ThemesViewAttrs): Promise<readonly KnowledgeRoot[]> {
    const workspaceId = attrs.scopes[0]?.workspaceId ?? '';
    try {
      return await attrs.client.listKnowledgeRoots({ workspaceId });
    } catch {
      return [];
    }
  }

  /** Offers the folder scope only when the backend would authorize it (an enrolled root). */
  function resolveScopes(attrs: ThemesViewAttrs): readonly RagScope[] {
    return attrs.scopes.filter(
      (scope) =>
        scope.kind !== 'currentFolder' ||
        (scope.folder != null && folderIsEnrolled(scope.folder, roots)),
    );
  }

  function rootLabel(root: KnowledgeRoot): string {
    return root.label.length > 0 ? root.label : folderName(root.location.uri);
  }

  /** Folder name and the documents indexed in it. */
  function rootOption(root: KnowledgeRoot): string {
    const count = root.indexedSources;
    return `${rootLabel(root)} · ${t('themes', 'folderDocuments', { count })}`;
  }

  function toggleRoot(rootId: string, checked: boolean): void {
    draftRoots = checked
      ? [...draftRoots.filter((id) => id !== rootId), rootId]
      : draftRoots.filter((id) => id !== rootId);
  }

  function rootsChanged(): boolean {
    const sorted = (ids: readonly string[]): string => [...ids].sort().join('\n');
    return sorted(draftRoots) !== sorted(appliedRoots);
  }

  function applyRoots(attrs: ThemesViewAttrs): void {
    const chosen = roots.map((root) => root.rootId).filter((id) => draftRoots.includes(id));
    if (chosen.length === 0) return;
    appliedRoots = chosen;
    draftRoots = chosen;
    attrs.onSelectRoots?.(chosen.length === roots.length ? [] : chosen);
    dialog = undefined;
    void load(attrs);
  }

  /** Folder multi-select: unrelated topics cluster poorly together, so analyse a chosen subset. */
  function hasRootsPanel(): boolean {
    return roots.length >= 2 && baseScope()?.kind === 'entireLibrary';
  }

  /** Folder dialog: the scope to analyse, then the folders a library scope narrows to. */
  function foldersBody(attrs: ThemesViewAttrs): Vnode {
    return m('.fm-themes-dialog-body.fm-themes-folders', [
      visibleScopes.length > 1
        ? m(ScopeRadios, {
            label: t('themes', 'scopeLabel'),
            options: visibleScopes.map((scope, index) => ({ id: index, label: scopeText(scope) })),
            checkedId: scopeIndex,
            disabled: busy,
            onchange: (index: number) => {
              if (index === scopeIndex) return;
              scopeIndex = index;
              void load(attrs);
            },
          })
        : undefined,
      hasRootsPanel()
        ? m('section.fm-themes-roots', [
            m('p.fm-themes-muted', t('themes', 'foldersHint')),
            m(
              'ul.fm-themes-root-list',
              roots.map((root) =>
                m(
                  'li',
                  { key: root.rootId },
                  tickBox({
                    className: 'fm-themes-checkbox',
                    label: rootOption(root),
                    checked: draftRoots.includes(root.rootId),
                    disabled: busy,
                    onToggle: (checked: boolean) => toggleRoot(root.rootId, checked),
                  }),
                ),
              ),
            ),
            m('.fm-themes-root-actions', [
              m(Button, {
                label: t('themes', 'applyFolders'),
                className: 'fm-themes-action',
                disabled: busy || draftRoots.length === 0 || !rootsChanged(),
                onclick: () => applyRoots(attrs),
              }),
              m(FlatButton, {
                label: t('themes', 'selectAllFolders'),
                disabled: busy || draftRoots.length === roots.length,
                onclick: () => {
                  draftRoots = roots.map((root) => root.rootId);
                },
              }),
            ]),
          ])
        : undefined,
    ]);
  }

  /** Invalidates both the visible export result and any completion still in flight. */
  function invalidateExport(): void {
    exportGeneration += 1;
    exporting = false;
    exportResult = undefined;
    if (dialog === 'export') dialog = undefined;
  }

  async function runExport(attrs: ThemesViewAttrs, themes: CorpusThemes): Promise<void> {
    const scope = activeScope();
    const folder = attrs.exportFolder;
    const currentResponse = response;
    if (
      scope === undefined ||
      folder === undefined ||
      exporting ||
      mode !== 'clusters' ||
      busy ||
      currentResponse?.outcome !== 'ready' ||
      currentResponse?.themes !== themes ||
      themesAreStale(themes, status)
    ) {
      return;
    }
    const onlyTheme = exportOnlySelected && typeof selected === 'number' ? selected : undefined;
    const fileName = exportFileName(
      exportFormat,
      new Date(),
      onlyTheme === undefined ? undefined : onlyTheme + 1,
    );
    // Join onto the pane's directory URI: the file lands where the user is browsing and both hosts
    // write it through the same provider path.
    const base = folder.uri.endsWith('/') ? folder.uri.slice(0, -1) : folder.uri;
    const analysisTicket = generation;
    const analysisFingerprint = themes.fingerprint;
    const exportTicket = ++exportGeneration;
    const isCurrent = (): boolean =>
      exportTicket === exportGeneration &&
      analysisTicket === generation &&
      mode === 'clusters' &&
      !busy &&
      response?.outcome === 'ready' &&
      response?.themes === themes &&
      response?.themes?.fingerprint === analysisFingerprint &&
      !themesAreStale(themes, status);
    exporting = true;
    exportResult = undefined;
    const trimmedBase = baseUri.trim();
    try {
      const saved = await attrs.client.exportCorpusThemes(
        withFacetFilters(
          {
            scope,
            format: exportFormat,
            destination: {
              providerId: folder.providerId,
              uri: `${base}/${encodeURIComponent(fileName)}`,
            },
            overwrite: false,
            themes: onlyTheme === undefined ? [] : [onlyTheme],
            labels: [
              ...themeExportLabels(themes, (number) => t('themes', 'themeNumber', { number })),
            ],
            includePassages,
            includeDocuments,
            ...(isSkos(exportFormat) && trimmedBase.length > 0 ? { baseUri: trimmedBase } : {}),
          },
          appliedFilters,
        ),
      );
      if (!isCurrent()) return;
      exportResult = {
        ok: true,
        text: t('themes', 'exportDone', { name: fileName, count: saved.themeCount }),
      };
      attrs.onExported?.(fileName);
    } catch (cause) {
      if (!isCurrent()) return;
      exportResult = { ok: false, text: errorMessage(cause, t('themes', 'exportFailed')) };
    } finally {
      if (isCurrent()) exporting = false;
      m.redraw();
    }
  }

  /** Export options. Document text and titles are opt-in; SKOS offers a base URI. */
  /** Export dialog: format, what to write, and the save action. */
  function exportBody(attrs: ThemesViewAttrs, themes: CorpusThemes): Vnode {
    const singleTheme = typeof selected === 'number';
    return m('.fm-themes-dialog-body.fm-themes-export', [
      m(FormatSelect, {
        id: 'fm-themes-export-format',
        label: t('themes', 'exportFormat'),
        options: EXPORT_FORMATS.map((entry) => ({
          id: entry.format,
          label: t('themes', entry.label),
        })),
        checkedId: exportFormat,
        onchange: (ids: CorpusThemeExportFormat[]) => {
          const [format] = ids;
          if (format !== undefined) exportFormat = format;
        },
      }),
      m(ExportScopeRadios, {
        label: t('themes', 'exportWhat'),
        options: [
          { id: 'all', label: t('themes', 'exportAll') },
          { id: 'selected', label: t('themes', 'exportSelected'), disabled: !singleTheme },
        ],
        checkedId: exportOnlySelected && singleTheme ? 'selected' : 'all',
        onchange: (id: 'all' | 'selected') => {
          exportOnlySelected = id === 'selected';
        },
      }),
      tickBox({
        className: 'fm-themes-checkbox',
        label: t('themes', 'exportPassages'),
        checked: includePassages,
        onToggle: (checked: boolean) => {
          includePassages = checked;
        },
      }),
      tickBox({
        className: 'fm-themes-checkbox',
        label: t('themes', 'exportDocuments'),
        checked: includeDocuments,
        onToggle: (checked: boolean) => {
          includeDocuments = checked;
        },
      }),
      isSkos(exportFormat)
        ? [
            m(TextInput, {
              id: 'fm-themes-export-base-uri',
              label: t('themes', 'exportBaseUri'),
              placeholder: 'https://example.org/themes/',
              value: baseUri,
              oninput: (value: string) => {
                baseUri = value;
              },
            }),
            m('p.fm-themes-muted', t('themes', 'exportBaseUriHint')),
          ]
        : undefined,
      m(Button, {
        label: exporting ? t('themes', 'exporting') : t('themes', 'exportRun'),
        className: 'fm-themes-action',
        disabled: exporting || busy || themesAreStale(themes, status),
        onclick: () => void runExport(attrs, themes),
      }),
      exportResult === undefined
        ? undefined
        : m(
            exportResult.ok ? 'p.fm-themes-notice' : 'p.fm-themes-error',
            { role: exportResult.ok ? 'status' : 'alert' },
            exportResult.text,
          ),
    ]);
  }

  function stopPolling(): void {
    if (poll !== undefined) clearInterval(poll);
    poll = undefined;
  }

  /** Drops cluster state that cannot be combined with a different filtered analysis. */
  function invalidateClusterAnalysis(): void {
    generation += 1;
    busy = false;
    response = undefined;
    status = undefined;
    selected = undefined;
    selectedPoint = undefined;
    hovered = undefined;
    dialog = undefined;
    invalidateExport();
  }

  async function refreshStatus(attrs: ThemesViewAttrs, ticket: number): Promise<void> {
    const scope = activeScope();
    if (scope === undefined) return;
    try {
      const next = await attrs.client.getCorpusThemeStatus(
        withFacetFilters({ scope }, appliedFilters),
      );
      if (ticket === generation) {
        status = next;
        if (
          response?.themes !== undefined &&
          response.themes !== null &&
          themesAreStale(response.themes, next)
        ) {
          invalidateExport();
        }
      }
    } catch {
      // The indicator is advisory; the next poll retries.
    }
    m.redraw();
  }

  /** Lists the folder's indexed photos; with no documents to show, the photos are the map. */
  async function probePhotos(attrs: ThemesViewAttrs, ticket: number): Promise<void> {
    const photos = attrs.photos;
    if (photos === undefined) return;
    try {
      const found = await photos.client.selectPhotosBySource({
        folder: photos.folder,
        recursive: true,
        includeMine: true,
      });
      if (ticket !== generation) return;
      photoCount = found.locations.length;
      if (photoCount === 0) {
        showPhotos = false;
        return;
      }
      photoController ??= new PhotoClusterController({
        client: photos.client,
        ...(photos.ops === undefined ? {} : { ops: photos.ops }),
        notify: () => m.redraw(),
      });
      photoController.startWith(photos.folder, found.locations);
      showPhotos = response?.outcome !== 'ready';
    } catch {
      // The photo map is optional; the document themes stay as they are.
    }
  }

  async function load(attrs: ThemesViewAttrs): Promise<void> {
    const scope = activeScope();
    if (scope === undefined) return;
    generation += 1;
    const ticket = generation;
    invalidateExport();
    // Never leave the previous analysis available to a queued export callback.
    response = undefined;
    status = undefined;
    busy = true;
    error = undefined;
    m.redraw();
    selected = undefined;
    selectedPoint = undefined;
    hovered = undefined;
    try {
      const result = await attrs.client.analyzeCorpusThemes(
        withFacetFilters({ scope }, appliedFilters),
      );
      if (ticket !== generation) return;
      response = result;
      status = undefined;
      await Promise.all([refreshStatus(attrs, ticket), probePhotos(attrs, ticket)]);
    } catch (cause) {
      if (ticket !== generation) return;
      response = undefined;
      error = errorMessage(cause, t('themes', 'loadFailed'));
    } finally {
      if (ticket === generation) busy = false;
      m.redraw();
    }
  }

  function selectTheme(theme: Selection): void {
    selected = selected === theme ? undefined : theme;
    selectedPoint = undefined;
  }

  async function searchWithinTheme(
    attrs: ThemesViewAttrs,
    themes: CorpusThemes,
    theme: number | null,
  ): Promise<void> {
    const scope = activeScope();
    if (scope === undefined) return;
    const ticket = generation;
    const currentResponse = response;
    const fingerprint = themes.fingerprint;
    const filterSignature = JSON.stringify(appliedFilters);
    const scopeSignature = JSON.stringify(scope);
    const isCurrent = (): boolean =>
      ticket === generation &&
      mode === 'clusters' &&
      !showPhotos &&
      !busy &&
      response === currentResponse &&
      response?.outcome === 'ready' &&
      response?.themes === themes &&
      themes.fingerprint === fingerprint &&
      JSON.stringify(appliedFilters) === filterSignature &&
      JSON.stringify(activeScope()) === scopeSignature;
    if (!isCurrent()) return;
    try {
      const { sourceIds } = await attrs.client.getCorpusThemeSources(
        withFacetFilters(
          {
            scope,
            theme,
            fingerprint,
          },
          appliedFilters,
        ),
      );
      if (!isCurrent()) return;
      error = undefined;
      // The trailing space lets the user keep typing straight after the theme words.
      attrs.onSearchSources(sourceIds, theme === null ? '' : `${themeLabel(theme, themes)} `);
    } catch (cause) {
      if (!isCurrent()) return;
      if (isThemesStale(cause)) {
        // The index moved on: show current themes instead of searching a stale set.
        void load(attrs);
        return;
      }
      error = errorMessage(cause, t('themes', 'searchFailed'));
    }
    if (isCurrent()) m.redraw();
  }

  function themeDetails(themes: CorpusThemes, attrs: ThemesViewAttrs): Vnode | undefined {
    if (selected === undefined) return undefined;
    const theme =
      selected === null ? undefined : themes.themes.find((item) => item.id === selected);
    const passages = selected === null ? themes.noTheme.passages : (theme?.passages ?? []);
    const minShare = attrs.minDocumentShare ?? DEFAULT_MIN_DOCUMENT_SHARE;
    const documents = topDocumentsForTheme(
      themes.documentMixtures,
      selected,
      TOP_DOCUMENTS,
      minShare,
    );
    const fail = (message: string): void => {
      error = message;
      m.redraw();
    };
    const picked = selectedPoint;
    return m('section.fm-themes-details', { 'aria-live': 'polite' }, [
      m('.fm-themes-details-head', [
        m('h4', selected === null ? t('themes', 'noTheme') : themeLabel(selected, themes)),
        m(
          'button.btn.fm-themes-search',
          {
            type: 'button',
            disabled: busy,
            onclick: () => void searchWithinTheme(attrs, themes, selected ?? null),
          },
          t('themes', 'searchInTheme'),
        ),
      ]),
      theme === undefined
        ? m('p.fm-themes-muted', t('themes', 'noThemeHint'))
        : m('.fm-themes-keywords', [
            m('h5', t('themes', 'keywords')),
            m(
              'ul.fm-themes-chips',
              usableKeywords(theme.keywords).map((keyword) =>
                m('li', { key: keyword.term }, keyword.term),
              ),
            ),
          ]),
      documents.length === 0
        ? undefined
        : m('.fm-themes-documents', [
            m('h5', t('themes', 'topDocuments')),
            m(
              'ol.fm-themes-document-list',
              documents.map((document) =>
                m('li', { key: document.sourceId }, [
                  m(
                    'a.fm-themes-source',
                    {
                      href: '#',
                      title: t('themes', 'openSource'),
                      onclick: (event: MouseEvent) => {
                        event.preventDefault();
                        void Promise.resolve(
                          attrs.onOpenPassage(documentAsPassage(document)),
                        ).catch((cause: unknown) =>
                          fail(errorMessage(cause, t('themes', 'openSourceFailed'))),
                        );
                      },
                    },
                    document.title.length > 0
                      ? cleanTitle(document.title)
                      : t('themes', 'untitled'),
                  ),
                  m('span.fm-themes-muted', ` · ${percentText(document.share)}`),
                ]),
              ),
            ),
          ]),
      theme === undefined || theme.concepts.length === 0
        ? undefined
        : m('.fm-themes-concepts', [
            m('h5', t('themes', 'concepts')),
            m(
              'ul.fm-themes-chips',
              theme.concepts.map((concept) =>
                m(
                  'li',
                  { key: concept.conceptId, title: concept.conceptId },
                  `${concept.label ?? conceptLabel(concept.conceptId)} (${concept.chunkCount})`,
                ),
              ),
            ),
          ]),
      picked === undefined
        ? undefined
        : m('.fm-themes-selected-point', [
            m('h5', t('themes', 'selectedPassage')),
            m('ul.fm-themes-passages', [
              passageRow(
                passages.find((item) => item.chunkId === picked.passage.chunkId) ?? picked.passage,
                attrs,
                fail,
                undefined,
                undefined,
                pinner(attrs),
              ),
            ]),
          ]),
      passages.length === 0
        ? undefined
        : m('.fm-themes-examples', [
            m('h5', t('themes', 'examples')),
            m('p.fm-themes-muted', t('themes', 'examplesHint')),
            m(
              'ul.fm-themes-passages',
              passages.map((passage) =>
                passageRow(passage, attrs, fail, undefined, undefined, pinner(attrs)),
              ),
            ),
          ]),
    ]);
  }

  function themeLabel(id: number, themes: CorpusThemes): string {
    const theme = themes.themes.find((item) => item.id === id);
    const keywords = theme === undefined ? '' : themeKeywordLabel(theme.keywords);
    return keywords.length > 0 ? keywords : t('themes', 'themeNumber', { number: id + 1 });
  }

  function openPoint(attrs: ThemesViewAttrs, point: ThemeMapPoint): void {
    selected = point.theme ?? null;
    selectedPoint = point;
    void Promise.resolve(attrs.onOpenPassage(point.passage)).catch((cause: unknown) => {
      error = errorMessage(cause, t('themes', 'openSourceFailed'));
      m.redraw();
    });
  }

  /** The map's points as a table, for keyboard and screen-reader use (task 0530). */
  function pointList(themes: CorpusThemes, open: (point: ThemeMapPoint) => void): m.Children {
    return m(PointTable, {
      caption: t('a11y', 'mapPoints'),
      rows: themes.mapPoints,
      rowKey: (point) => point.passage.chunkId,
      onActivate: open,
      columns: [
        {
          id: 'document',
          label: t('a11y', 'document'),
          value: (point) => cleanTitle(point.passage.title),
        },
        {
          id: 'theme',
          label: t('a11y', 'theme'),
          value: (point) =>
            point.theme == null ? t('themes', 'noTheme') : themeLabel(point.theme, themes),
        },
        {
          id: 'excerpt',
          label: t('a11y', 'excerpt'),
          value: (point) => decodeEntities(point.passage.excerpt),
        },
      ],
    });
  }

  function themeList(themes: CorpusThemes): Vnode {
    const row = (key: number | null, label: string, chunkCount: number, share: number): Vnode =>
      m(
        'li',
        { key: key ?? 'none' },
        m(
          'button.fm-themes-row',
          {
            type: 'button',
            'aria-pressed': String(selected === key),
            title: t('themes', 'selectTheme'),
            onclick: () => selectTheme(key),
          },
          [
            m('span.fm-themes-swatch', {
              style: { background: key === null ? NO_THEME_COLOUR : themeColour(key) },
              'aria-hidden': 'true',
            }),
            m('span.fm-themes-row-label', label),
            m('span.fm-themes-muted', `${chunkCount} · ${percentText(share)}`),
          ],
        ),
      );
    // Keyed rows must not be mixed with a hole: Mithril rejects a fragment that does.
    const rows = themes.themes.map((theme) =>
      row(theme.id, themeLabel(theme.id, themes), theme.chunkCount, theme.share),
    );
    if (themes.noTheme.chunkCount > 0) {
      rows.push(row(null, t('themes', 'noTheme'), themes.noTheme.chunkCount, themes.noTheme.share));
    }
    return m('ul.fm-themes-list', { 'aria-label': t('themes', 'listHeading') }, rows);
  }

  function outcomeMessage(result: CorpusThemesResponse): string | undefined {
    switch (result.outcome) {
      case 'ready':
        return undefined;
      case 'profileTooWeak':
        return t('themes', 'outcomeProfileTooWeak', { model: result.modelId });
      case 'insufficientContent':
        return t('themes', 'outcomeInsufficient');
      case 'noContent':
        return t('themes', 'outcomeNoContent');
    }
  }

  function start(attrs: ThemesViewAttrs): void {
    scopeIndex = 0;
    busy = true;
    visibleScopes = attrs.scopes.filter((scope) => scope.kind !== 'currentFolder');
    void loadRoots(attrs).then((loaded) => {
      roots = loaded;
      appliedRoots = validRootSelection(attrs.selectedRootIds ?? [], roots);
      draftRoots = appliedRoots;
      visibleScopes = resolveScopes(attrs);
      void load(attrs);
    });
    stopPolling();
    poll = setInterval(() => {
      if (!busy) void refreshStatus(attrs, generation);
    }, STATUS_POLL_MS);
  }

  return {
    oncreate: ({ attrs }) => start(attrs),
    onremove: () => {
      generation += 1;
      stopPolling();
    },
    view: ({ attrs }) => {
      const photoMode = showPhotos && photoController !== undefined && attrs.photos !== undefined;
      const themes = photoMode ? undefined : (response?.themes ?? undefined);
      const message = response === undefined || photoMode ? undefined : outcomeMessage(response);
      const stale = themes !== undefined && themesAreStale(themes, status);
      return m('.fm-themes.fm-themes-view', [
        m('.fm-breadcrumb-row.fm-themes-breadcrumb', [
          m('nav.fm-breadcrumb.fm-themes-crumbs', { 'aria-label': t('themes', 'title') }, [
            m(
              'span.fm-breadcrumb-segment.fm-themes-crumb',
              activeScope() === undefined ? undefined : scopeText(activeScope() as RagScope),
            ),
            themes === undefined
              ? undefined
              : m(
                  'span.fm-breadcrumb-segment.fm-themes-crumb',
                  t('themes', 'analysed', {
                    documents: themes.documentCount,
                    passages: themes.chunkCount,
                    shown: themes.mapPoints.length,
                  }),
                ),
          ]),
          photoCount > 0 && response?.outcome === 'ready'
            ? m(
                'button.btn-flat.fm-themes-photos-toggle',
                {
                  type: 'button',
                  onclick: () => {
                    showPhotos = !showPhotos;
                  },
                },
                t('themes', showPhotos ? 'showDocuments' : 'showPhotos'),
              )
            : undefined,
          hasRootsPanel() && !photoMode
            ? tooltip(
                t('themes', 'foldersTab'),
                m(
                  IconButton,
                  {
                    className: 'fm-themes-icon',
                    'aria-label': t('themes', 'foldersTab'),
                    onclick: () => {
                      dialog = 'folders';
                    },
                  },
                  folderOpenIcon({ size: 16 }),
                ),
              )
            : undefined,
          mode !== 'clusters' ||
          attrs.exportFolder === undefined ||
          themes === undefined ||
          busy ||
          stale
            ? undefined
            : tooltip(
                t('themes', 'exportTitle'),
                m(
                  IconButton,
                  {
                    className: 'fm-themes-icon',
                    'aria-label': t('themes', 'exportTitle'),
                    onclick: () => {
                      dialog = 'export';
                    },
                  },
                  downloadIcon({ size: 16 }),
                ),
              ),
          attrs.onNewTab === undefined ? undefined : newTabButton(attrs.onNewTab),
        ]),
        m('.fm-themes-scroll', [
          m('.fm-themes-content', [
            photoMode
              ? undefined
              : m(
                  '.fm-themes-modes',
                  { role: 'tablist' },
                  (['clusters', 'vocabulary'] as const).map((id) =>
                    m(
                      'button.btn-flat.fm-themes-mode',
                      {
                        type: 'button',
                        role: 'tab',
                        'aria-selected': String(mode === id),
                        class: mode === id ? 'is-active' : '',
                        onclick: () => {
                          if (mode === id) return;
                          invalidateClusterAnalysis();
                          mode = id;
                          // Returning to clusters must refresh a population that was filtered
                          // while the vocabulary panel was mounted.
                          if (id === 'clusters') void load(attrs);
                        },
                      },
                      t('themes', id === 'clusters' ? 'modeClusters' : 'modeVocabulary'),
                    ),
                  ),
                ),
            mode === 'clusters' && !photoMode
              ? m(FacetFiltersView, {
                  busy,
                  draft: filterDraft,
                  onDraftChange: (draft) => {
                    filterDraft = draft;
                  },
                  onApply: (filters) => {
                    appliedFilters = filters;
                    void load(attrs);
                  },
                })
              : undefined,
            cases?.message() === undefined
              ? undefined
              : m('p.fm-themes-notice.fm-case-message', { role: 'status' }, cases.message()),
            mode === 'vocabulary' && !photoMode
              ? m(VocabularyThemesPanel, {
                  client: attrs.client,
                  ...(attrs.labellingJobs === undefined
                    ? {}
                    : { labellingJobs: attrs.labellingJobs }),
                  scope: activeScope(),
                  renderPassage: (passage, failed, decision, explanation) =>
                    passageRow(passage, attrs, failed, decision, explanation, pinner(attrs)),
                  onPin: pinner(attrs),
                  renderCases: (analysis) => m(CasePanel, { cases: casesFor(attrs), analysis }),
                  onSearchSources: attrs.onSearchSources,
                  appliedFilters,
                  filterDraft,
                  onFiltersApply: (filters) => {
                    appliedFilters = filters;
                    invalidateClusterAnalysis();
                  },
                  onFilterDraftChange: (draft) => {
                    filterDraft = draft;
                  },
                })
              : undefined,
            ...(mode === 'vocabulary' && !photoMode
              ? []
              : [
                  busy
                    ? m('.fm-themes-progress', { role: 'status', 'aria-busy': 'true' }, [
                        m('span', t('themes', 'analyzing')),
                        m(Skeleton, { count: 4, className: 'fm-themes-skeleton' }),
                      ])
                    : undefined,
                  error === undefined
                    ? undefined
                    : m('p.fm-themes-error', { role: 'alert' }, error),
                  message === undefined
                    ? undefined
                    : m('p.fm-themes-notice', { role: 'status' }, message),
                  themes?.responseTruncated === true
                    ? m('p.fm-themes-notice', { role: 'status' }, t('themes', 'responseTruncated'))
                    : undefined,
                  stale
                    ? m('.fm-themes-notice.fm-themes-stale', { role: 'status' }, [
                        m('span', t('themes', 'stale')),
                        m(
                          'button.btn-flat',
                          { type: 'button', disabled: busy, onclick: () => void load(attrs) },
                          t('themes', 'refresh'),
                        ),
                      ])
                    : undefined,
                  photoMode && photoController !== undefined && attrs.photos !== undefined
                    ? m(PhotoClusterBody, {
                        controller: photoController,
                        client: attrs.photos.thumbnails,
                      })
                    : undefined,
                  themes === undefined
                    ? undefined
                    : m('.fm-themes-body', [
                        m('.fm-themes-layout', [
                          m('.fm-themes-map', [
                            m('h4', t('themes', 'mapHeading')),
                            viewToggle(mapAs, (next) => {
                              mapAs = next;
                              hovered = undefined;
                            }),
                            mapAs === 'list'
                              ? pointList(themes, (point) => openPoint(attrs, point))
                              : [
                                  m(Scatter, {
                                    points: themes.mapPoints,
                                    selected,
                                    hovered,
                                    onHover: (point) => {
                                      hovered = point;
                                    },
                                    onPick: (point) => openPoint(attrs, point),
                                  }),
                                  m(
                                    'p.fm-themes-muted',
                                    t(
                                      'themes',
                                      themes.mapSampled || themes.mapPointsTruncated
                                        ? 'mapLabelSampled'
                                        : 'mapLabel',
                                      { points: themes.mapPoints.length },
                                    ),
                                  ),
                                ],
                          ]),
                          m('.fm-themes-listing', [
                            m('h4', t('themes', 'listHeading')),
                            themeList(themes),
                          ]),
                        ]),
                        m(
                          'p.fm-themes-hover',
                          { role: 'status' },
                          hovered === undefined
                            ? undefined
                            : [
                                m('strong', cleanTitle(hovered.passage.title)),
                                ` — ${decodeEntities(hovered.passage.excerpt)}`,
                              ],
                        ),
                        themeDetails(themes, attrs),
                        photoMode || activeScope() === undefined
                          ? undefined
                          : m(ThemeGapsPanel, {
                              client: attrs.client,
                              scope: activeScope() as RagScope,
                              fingerprint: themes.fingerprint,
                              facets: appliedFilters,
                              labelOf: (id) => themeLabel(id, themes as CorpusThemes),
                              renderPassage: (passage) => passageRow(passage, attrs, fail),
                              ...(attrs.labellingJobs === undefined
                                ? {}
                                : { onLabelling: () => void attrs.labellingJobs?.refresh() }),
                            }),
                      ]),
                ]),
          ]),
        ]),
        dialog === undefined
          ? undefined
          : m(LazyModalPanel, {
              className: 'fm-dense-modal fm-themes-dialog',
              title:
                dialog === 'folders' ? t('themes', 'foldersHeading') : t('themes', 'exportTitle'),
              isOpen: true,
              closeOnEsc: true,
              onToggle: (open: boolean) => {
                if (!open) {
                  if (dialog === 'export') invalidateExport();
                  dialog = undefined;
                }
              },
              description:
                dialog === 'folders'
                  ? foldersBody(attrs)
                  : themes === undefined
                    ? undefined
                    : exportBody(attrs, themes),
            }),
      ]);
    },
  };
};
