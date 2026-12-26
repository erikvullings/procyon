import type { DiffSegment } from '../../models';
import type { TokenSpan } from '../editor/line-highlight';

export interface DiffSpan extends TokenSpan {
  readonly changed: boolean;
}

/** Overlays the backend's intra-line change segments on the syntax spans of the same line. */
export function diffSpans(
  spans: readonly TokenSpan[],
  segments: readonly DiffSegment[],
): readonly DiffSpan[] {
  if (segments.length === 0) return spans.map((span) => ({ ...span, changed: false }));
  const result: DiffSpan[] = [];
  let index = 0;
  let used = 0;
  for (const segment of segments) {
    let remaining = segment.text.length;
    while (remaining > 0) {
      const span = spans[index];
      if (span === undefined) return result;
      const take = Math.min(remaining, span.text.length - used);
      result.push({ ...span, text: span.text.slice(used, used + take), changed: segment.changed });
      remaining -= take;
      used += take;
      if (used === span.text.length) {
        index += 1;
        used = 0;
      }
    }
  }
  return result;
}
