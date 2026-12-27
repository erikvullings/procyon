/** Two files as hex side by side, with jumping to the next differing byte. */
import type { OperationClient } from '../../api/client/operation-client.ts';
import { errorText } from '../../i18n';
import { type ByteSource, createByteSource, type RangeClient } from './byte-source';
import type { NamedLocation } from './edit-session';
import type { Side } from './line-diff';
import type { RevealRow } from './virtual-rows';

export const BYTES_PER_ROW = 16;

export type HexClient = RangeClient & Pick<OperationClient, 'diffFiles'>;

export interface HexDiffSession {
  readonly rowCount: number;
  readonly sources: Readonly<Record<Side, ByteSource>>;
  /** The difference last jumped to. */
  difference(): number | undefined;
  reveal(): RevealRow | undefined;
  /** Whether there is no difference after the current one. */
  exhausted(): boolean;
  searching(): boolean;
  failure(): string | undefined;
  next(): void;
  dispose(): void;
}

export function createHexDiffSession(
  client: HexClient,
  request: { readonly left: NamedLocation; readonly right: NamedLocation },
  compared: {
    readonly leftSize: number;
    readonly rightSize: number;
    readonly firstDifferenceOffset?: number | null | undefined;
  },
  redraw: () => void,
): HexDiffSession {
  const sources = {
    left: createByteSource(client, request.left.location, compared.leftSize, redraw),
    right: createByteSource(client, request.right.location, compared.rightSize, redraw),
  };
  const abort = new AbortController();
  let difference: number | undefined;
  let reveal: RevealRow | undefined;
  let exhausted = compared.firstDifferenceOffset == null;
  let searching = false;
  let failure: string | undefined;

  const show = (offset: number) => {
    difference = offset;
    reveal = { row: Math.floor(offset / BYTES_PER_ROW) };
  };
  if (compared.firstDifferenceOffset != null) show(compared.firstDifferenceOffset);

  return {
    rowCount: Math.ceil(Math.max(compared.leftSize, compared.rightSize) / BYTES_PER_ROW),
    sources,
    difference: () => difference,
    reveal: () => reveal,
    exhausted: () => exhausted,
    searching: () => searching,
    failure: () => failure,
    next: () => {
      if (searching || exhausted || difference === undefined) return;
      searching = true;
      // The next row: every differing byte of the current one is already on screen.
      const fromOffset = (Math.floor(difference / BYTES_PER_ROW) + 1) * BYTES_PER_ROW;
      client
        .diffFiles(request.left.location, request.right.location, { fromOffset }, abort.signal)
        .then((result) => {
          if (abort.signal.aborted) return;
          searching = false;
          if (result.firstDifferenceOffset == null) exhausted = true;
          else show(result.firstDifferenceOffset);
          redraw();
        })
        .catch((error: unknown) => {
          if (abort.signal.aborted) return;
          searching = false;
          failure = errorText(error);
          redraw();
        });
    },
    dispose: () => {
      abort.abort();
      sources.left.dispose();
      sources.right.dispose();
    },
  };
}
