/** CodeMirror decorations of one side of a merge: changed lines and a copy button per hunk. */
import { type Extension, RangeSetBuilder } from '@codemirror/state';
import { Decoration, EditorView, GutterMarker, gutter } from '@codemirror/view';
import type { Hunk, Side } from './line-diff';

class CopyMarker extends GutterMarker {
  constructor(
    private readonly label: string,
    private readonly arrow: string,
    private readonly run: () => void,
  ) {
    super();
  }
  override toDOM(): Node {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'fm-merge-copy';
    button.textContent = this.arrow;
    button.title = this.label;
    button.setAttribute('aria-label', this.label);
    button.addEventListener('click', this.run);
    return button;
  }
}

export function mergeSideExtension(options: {
  readonly side: Side;
  readonly hunks: readonly Hunk[];
  readonly current: number;
  readonly label: string;
  /** False when the other side is never written. */
  readonly canCopy: boolean;
  readonly onCopy: (index: number) => void;
}): Extension {
  const { side, hunks, current, label, canCopy, onCopy } = options;
  const ranges = hunks.map((hunk) =>
    side === 'left' ? ([hunk.aStart, hunk.aEnd] as const) : ([hunk.bStart, hunk.bEnd] as const),
  );
  const changed = Decoration.line({ class: `fm-merge-changed fm-merge-changed-${side}` });
  const active = Decoration.line({
    class: `fm-merge-changed fm-merge-changed-${side} fm-merge-current`,
  });
  return [
    EditorView.decorations.compute(['doc'], (state) => {
      const builder = new RangeSetBuilder<Decoration>();
      ranges.forEach(([start, end], index) => {
        for (let line = start; line < Math.min(end, state.doc.lines); line++) {
          const from = state.doc.line(line + 1).from;
          builder.add(from, from, index === current ? active : changed);
        }
      });
      return builder.finish();
    }),
    canCopy
      ? gutter({
          class: 'fm-merge-gutter',
          lineMarker: (view, block) => {
            const line = view.state.doc.lineAt(block.from).number - 1;
            // An empty range sits before its start line, or on the last line when it is at the end.
            const index = ranges.findIndex(
              ([start]) => Math.min(start, view.state.doc.lines - 1) === line,
            );
            return index < 0
              ? null
              : new CopyMarker(label, side === 'left' ? '→' : '←', () => onCopy(index));
          },
        })
      : [],
  ];
}
