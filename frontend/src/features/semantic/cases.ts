import m from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import type {
  Case,
  CaseChange,
  CaseExportFormat,
  CaseManifest,
  ConceptAnalysisRequest,
  ManifestCheck,
  ThemePassage,
} from '../../models';

/** The concept a passage was being looked at under. */
export interface PinContext {
  readonly vocabularyId: string;
  readonly conceptUri: string;
}

/** The cases of one workspace and the one findings are pinned to. */
export interface Cases {
  readonly list: () => readonly Case[];
  readonly active: () => Case | undefined;
  readonly select: (caseId: string) => void;
  /** The last thing that happened, for the status line. */
  readonly message: () => string | undefined;
  readonly load: (workspaceId: string) => Promise<void>;
  readonly change: (workspaceId: string, change: CaseChange) => Promise<void>;
  /** Pins to the active case, creating the first one when there is none. */
  readonly pin: (workspaceId: string, passage: ThemePassage, context?: PinContext) => Promise<void>;
  readonly exportActive: (
    format: CaseExportFormat,
    analysis: ConceptAnalysisRequest,
  ) => Promise<void>;
  readonly verify: (manifest: CaseManifest) => Promise<ManifestCheck | undefined>;
}

function save(name: string, content: string): void {
  const url = URL.createObjectURL(new Blob([content], { type: 'text/plain;charset=utf-8' }));
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = name;
  anchor.click();
  URL.revokeObjectURL(url);
}

/** The manifest of an exported JSON Lines file (its first line) or of a manifest JSON file. */
export function manifestOf(content: string): CaseManifest | undefined {
  for (const candidate of [content, content.split('\n', 1)[0] ?? '']) {
    try {
      const value = JSON.parse(candidate) as { manifest?: CaseManifest } & Partial<CaseManifest>;
      const manifest = value.manifest ?? (value as CaseManifest);
      if (typeof manifest.vocabularyDigest === 'string') return manifest;
    } catch {
      // The next candidate may still parse.
    }
  }
  return undefined;
}

export function createCases(client: () => SemanticClient): Cases {
  let cases: Case[] = [];
  let activeId: string | undefined;
  let message: string | undefined;
  let loaded: string | undefined;
  // Changes run one after another, so two quick pins do not both create a first case.
  let queue: Promise<unknown> = Promise.resolve();

  const active = () => cases.find((candidate) => candidate.id === activeId) ?? cases[0];

  function failed(cause: unknown): void {
    message = cause instanceof Error && cause.message ? cause.message : t('themes', 'caseFailed');
  }

  function queued<T>(work: () => Promise<T>): Promise<T | undefined> {
    const next = queue.then(async () => {
      try {
        return await work();
      } catch (cause) {
        failed(cause);
        return undefined;
      } finally {
        m.redraw();
      }
    });
    queue = next;
    return next;
  }

  function store(changed: Case): void {
    cases = cases.some((candidate) => candidate.id === changed.id)
      ? cases.map((candidate) => (candidate.id === changed.id ? changed : candidate))
      : [...cases, changed];
  }

  async function fetch(workspaceId: string): Promise<void> {
    if (loaded === workspaceId) return;
    // Another workspace's cases must not be shown or edited while these are read.
    cases = [];
    activeId = undefined;
    cases = [...(await client().listCases({ workspaceId }))];
    loaded = workspaceId;
  }

  async function apply(workspaceId: string, change: CaseChange): Promise<Case> {
    const changed = await client().updateCase({ workspaceId, change });
    store(changed);
    if (change.action === 'create') activeId = changed.id;
    return changed;
  }

  return {
    list: () => cases,
    active,
    select: (caseId) => {
      activeId = caseId;
    },
    message: () => message,
    load: async (workspaceId) => {
      await queued(() => fetch(workspaceId));
    },
    change: async (workspaceId, change) => {
      message = undefined;
      await queued(() => apply(workspaceId, change));
    },
    pin: async (workspaceId, passage, context) => {
      await queued(async () => {
        await fetch(workspaceId);
        const target =
          active() ??
          (await apply(workspaceId, { action: 'create', name: t('themes', 'caseDefaultName') }));
        const changed = await apply(workspaceId, {
          action: 'add',
          caseId: target.id,
          item: {
            sourceId: passage.sourceId,
            chunkId: passage.chunkId,
            ...context,
          },
        });
        activeId = changed.id;
        message = t('themes', 'casePinned', { name: changed.name });
      });
    },
    exportActive: async (format, analysis) => {
      await queued(async () => {
        const target = active();
        if (target === undefined) return;
        const exported = await client().exportCase({ caseId: target.id, format, analysis });
        save(exported.fileName, exported.content);
        // The export is in the case's log now.
        cases = [...(await client().listCases({ workspaceId: analysis.scope.workspaceId }))];
      });
    },
    verify: (manifest) => queued(() => client().verifyCaseManifest({ manifest })),
  };
}
