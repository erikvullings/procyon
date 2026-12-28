/**
 * Feeds a media element from numbered fragmented MP4 parts through `MediaSource` (task 0519):
 * the initialization segment first, then the fragments around the playback position. Seeking
 * fetches the fragments of the new position; data far behind is dropped.
 */

/** Seconds kept buffered ahead of the playback position. */
const AHEAD_SECONDS = 30;
/** Seconds kept behind it. */
const BEHIND_SECONDS = 30;

export interface MsePlayerOptions {
  readonly mimeType: string;
  readonly durationSeconds: number;
  readonly fragmentStarts: readonly number[];
  /** Bytes of fragment `part`, or of the initialization segment without one. */
  readonly load: (part: number | undefined, signal: AbortSignal) => Promise<ArrayBuffer>;
  readonly onError: (error: unknown) => void;
  readonly createMediaSource?: () => MediaSource;
}

/** The fragment playing at `seconds`. */
export function fragmentAt(starts: readonly number[], seconds: number): number {
  let found = 0;
  for (let index = 1; index < starts.length; index += 1) {
    if ((starts[index] ?? Number.POSITIVE_INFINITY) > seconds) break;
    found = index;
  }
  return found;
}

/** The next fragment to fetch for playback at `seconds`, if any is wanted. */
export function nextFragment(
  starts: readonly number[],
  appended: ReadonlySet<number>,
  seconds: number,
): number | undefined {
  for (let index = fragmentAt(starts, seconds); index < starts.length; index += 1) {
    if ((starts[index] ?? 0) > seconds + AHEAD_SECONDS) return undefined;
    if (!appended.has(index)) return index;
  }
  return undefined;
}

export class MsePlayer {
  private readonly source: MediaSource;
  private readonly url: string;
  private readonly abort = new AbortController();
  private readonly appended = new Set<number>();
  private buffer: SourceBuffer | undefined;
  private busy = false;
  private readonly wake = (): void => void this.pump();

  constructor(
    private readonly media: HTMLMediaElement,
    private readonly options: MsePlayerOptions,
  ) {
    this.source = options.createMediaSource?.() ?? new MediaSource();
    this.url = URL.createObjectURL(this.source);
    this.source.addEventListener('sourceopen', () => void this.start(), { once: true });
    media.addEventListener('timeupdate', this.wake);
    media.addEventListener('seeking', this.wake);
    media.src = this.url;
  }

  dispose(): void {
    this.abort.abort();
    this.media.removeEventListener('timeupdate', this.wake);
    this.media.removeEventListener('seeking', this.wake);
    URL.revokeObjectURL(this.url);
  }

  private async start(): Promise<void> {
    await this.guard(async () => {
      this.buffer = this.source.addSourceBuffer(this.options.mimeType);
      if (this.options.durationSeconds > 0) this.source.duration = this.options.durationSeconds;
      await this.append(await this.options.load(undefined, this.abort.signal));
    });
    await this.pump();
  }

  /** Fetches fragments until enough is buffered; one run at a time. */
  async pump(): Promise<void> {
    if (this.busy || this.buffer === undefined) return;
    this.busy = true;
    await this.guard(async () => {
      for (;;) {
        const next = nextFragment(
          this.options.fragmentStarts,
          this.appended,
          this.media.currentTime,
        );
        if (next === undefined || this.abort.signal.aborted) break;
        const bytes = await this.options.load(next, this.abort.signal);
        await this.appendMakingRoom(bytes);
        this.appended.add(next);
        this.skipStartGap();
        if (next === this.options.fragmentStarts.length - 1) this.finish();
      }
    });
    this.busy = false;
  }

  private async guard(work: () => Promise<void>): Promise<void> {
    try {
      await work();
    } catch (error) {
      if (!this.abort.signal.aborted) {
        this.abort.abort();
        this.options.onError(error);
      }
    }
  }

  /** The first frame may start a little after zero. */
  private skipStartGap(): void {
    const { buffered, currentTime } = this.media;
    if (buffered.length === 0) return;
    const start = buffered.start(0);
    if (currentTime < start && start - currentTime < 1) this.media.currentTime = start;
  }

  private finish(): void {
    if (this.source.readyState === 'open' && this.buffer?.updating === false) {
      this.source.endOfStream();
    }
  }

  private settled(buffer: SourceBuffer, change: () => void): Promise<void> {
    return new Promise((resolve, reject) => {
      const done = (): void => {
        buffer.removeEventListener('updateend', done);
        buffer.removeEventListener('error', failed);
        resolve();
      };
      const failed = (): void => {
        buffer.removeEventListener('updateend', done);
        reject(new Error('the video data was refused'));
      };
      buffer.addEventListener('updateend', done);
      buffer.addEventListener('error', failed);
      try {
        change();
      } catch (error) {
        buffer.removeEventListener('updateend', done);
        buffer.removeEventListener('error', failed);
        reject(error);
      }
    });
  }

  private append(bytes: ArrayBuffer): Promise<void> {
    const buffer = this.buffer;
    if (buffer === undefined) return Promise.resolve();
    return this.settled(buffer, () => buffer.appendBuffer(bytes));
  }

  private async appendMakingRoom(bytes: ArrayBuffer): Promise<void> {
    try {
      await this.append(bytes);
    } catch (error) {
      if (!(error instanceof DOMException) || error.name !== 'QuotaExceededError') throw error;
      await this.evict();
      await this.append(bytes);
    }
  }

  private async evict(): Promise<void> {
    const buffer = this.buffer;
    const limit = this.media.currentTime - BEHIND_SECONDS;
    if (buffer === undefined || limit <= 0) return;
    await this.settled(buffer, () => buffer.remove(0, limit));
    const starts = this.options.fragmentStarts;
    for (const index of this.appended) {
      if ((starts[index] ?? 0) < limit) this.appended.delete(index);
    }
  }
}
