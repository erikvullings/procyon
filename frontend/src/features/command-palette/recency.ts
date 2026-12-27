/** When each command was last used, kept across restarts for the palette's "Recently used". */

const STORAGE_KEY = 'fm.recentCommands';
const KEPT = 30;

function load(storage: Storage | undefined): readonly (readonly [string, number])[] {
  try {
    const parsed: unknown = JSON.parse(storage?.getItem(STORAGE_KEY) ?? '[]');
    return Array.isArray(parsed)
      ? parsed.filter(
          (pair): pair is [string, number] =>
            Array.isArray(pair) && typeof pair[0] === 'string' && typeof pair[1] === 'number',
        )
      : [];
  } catch {
    return [];
  }
}

export class CommandRecency extends Map<string, number> {
  constructor(private readonly storage: Storage | undefined = globalThis.localStorage) {
    super();
    for (const [id, usedAt] of load(storage)) super.set(id, usedAt);
  }

  override set(id: string, usedAt: number): this {
    super.set(id, usedAt);
    const newest = [...this].sort((left, right) => right[1] - left[1]).slice(0, KEPT);
    try {
      this.storage?.setItem(STORAGE_KEY, JSON.stringify(newest));
    } catch {
      // Storage can be full or unavailable; the list still works for this run.
    }
    return this;
  }
}
