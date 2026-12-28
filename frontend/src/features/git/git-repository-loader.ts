import m from 'mithril';

import type { WorkspaceClient } from '../../api/client/workspace-client';
import type { GitRepositoryState, Location } from '../../models';

type GitRepositoryClient = Pick<WorkspaceClient, 'gitRepository'>;

/** How long a folder's git state is trusted before the next render refreshes it in the
 * background (a branch can change outside the app, in a terminal for instance). */
const STALE_AFTER_MS = 3_000;

interface Cached {
  /** `undefined` when the folder is not in a git working tree. */
  readonly repository: GitRepositoryState | undefined;
  readonly loadedAt: number;
}

/** Lazily resolves and caches the git state of the working tree that owns a folder (task 0331),
 * without delaying pane rendering. A cached value keeps showing while a stale one refreshes, and a
 * redraw happens only when the state actually changed. Mirrors `FinderTagsLoader`'s lazy/dedup shape. */
export class GitRepositoryLoader {
  private readonly cache = new Map<string, Cached>();
  private readonly pending = new Set<string>();

  constructor(
    private readonly client: GitRepositoryClient,
    private readonly redraw: () => void = m.redraw,
    private readonly now: () => number = Date.now,
  ) {}

  /** The folder's git state if it is in a working tree; loads or refreshes it as a side effect. */
  repository(location: Location): GitRepositoryState | undefined {
    // `file` is the demo tree of the mock runtime; real hosts only have `local` working trees.
    if (location.providerId !== 'local' && location.providerId !== 'file') return undefined;
    const key = location.uri;
    const cached = this.cache.get(key);
    if (cached === undefined || this.now() - cached.loadedAt > STALE_AFTER_MS) this.load(location);
    return cached?.repository;
  }

  /** Drops the cached state, so the next render loads it again (after a switch, pull or push). */
  invalidate(location: Location): void {
    this.cache.delete(location.uri);
    this.redraw();
  }

  private load(location: Location): void {
    const key = location.uri;
    if (this.pending.has(key)) return;
    this.pending.add(key);
    const previous = this.cache.get(key)?.repository;
    void this.client
      .gitRepository({ location })
      .then((result) => result.repository ?? undefined)
      .catch(() => undefined)
      .then((repository) => {
        this.cache.set(key, { repository, loadedAt: this.now() });
        if (JSON.stringify(repository) !== JSON.stringify(previous)) this.redraw();
      })
      .finally(() => {
        this.pending.delete(key);
      });
  }
}
