/** Two editors side by side with per-hunk copying and a save button per side (task 0513). */
import { undo } from '@codemirror/commands';
import type { Extension } from '@codemirror/state';
import { EditorView, ViewPlugin } from '@codemirror/view';
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import { CodeMirrorEditor } from '../editor/code-mirror-editor';
import type { EditedFile } from './edit-session';
import { correspondingLine, type Side } from './line-diff';
import { mergeSideExtension } from './merge-gutter';
import type { MergeSession } from './merge-session';

export interface MergeViewAttrs {
  readonly session: MergeSession;
  readonly names: Readonly<Record<Side, string>>;
}

/** Character offset of the start of a zero-based line, clamped to the text. */
export function lineOffset(content: string, line: number): number {
  let offset = 0;
  for (let index = 0; index < line; index++) {
    const next = content.indexOf('\n', offset);
    if (next < 0) break;
    offset = next + 1;
  }
  return offset;
}

/** Messages and remedies for a file that could not be read or written. */
export function saveProblems(file: EditedFile): m.Children {
  const state = file.state();
  if (state.status === 'loading') return m('p', { role: 'status' }, t('fileDiff', 'loading'));
  if (state.status === 'error') return m('p.fm-field-error', { role: 'alert' }, state.message);
  if (state.conflict) {
    return m('.fm-merge-problem', { role: 'alert' }, [
      m('span.fm-field-error', t('fileDiff', 'changedOnDisk')),
      m(
        'button',
        { type: 'button', onclick: () => void file.controller.save(true) },
        t('fileDiff', 'overwrite'),
      ),
      m(
        'button',
        { type: 'button', onclick: () => void file.controller.reload() },
        t('fileDiff', 'discardAndReload'),
      ),
    ]);
  }
  if (state.error === undefined) return undefined;
  return m('.fm-merge-problem', { role: 'alert' }, [
    m('span.fm-field-error', state.error),
    state.encoding === undefined || state.encoding.toLowerCase() === 'utf-8'
      ? undefined
      : m(
          'button',
          { type: 'button', onclick: () => void file.controller.saveAsUtf8() },
          t('fileDiff', 'saveAsUtf8'),
        ),
  ]);
}

export const MergeView: FactoryComponent<MergeViewAttrs> = () => {
  const views: Partial<Record<Side, EditorView>> = {};
  const following: Partial<Record<Side, boolean>> = {};
  let session: MergeSession | undefined;

  // Scrolling one side brings the corresponding line of the other to the top.
  function follow(side: Side, view: EditorView): void {
    if (following[side] === true) {
      following[side] = false;
      return;
    }
    const otherSide: Side = side === 'left' ? 'right' : 'left';
    const other = views[otherSide];
    if (other === undefined || session === undefined) return;
    const block = view.lineBlockAtHeight(view.scrollDOM.scrollTop);
    const line = view.state.doc.lineAt(block.from).number - 1;
    const target = correspondingLine(session.hunks(), line, side);
    const clamped = Math.min(Math.max(target, 0), other.state.doc.lines - 1);
    // Keeping how far the line is scrolled past, so the sides stay level between lines.
    const top =
      other.lineBlockAt(other.state.doc.line(clamped + 1).from).top +
      (view.scrollDOM.scrollTop - block.top);
    if (Math.abs(other.scrollDOM.scrollTop - top) <= 1) return;
    following[otherSide] = true;
    other.scrollDOM.scrollTop = top;
  }

  const tracking = (side: Side): Extension => [
    ViewPlugin.define((view) => {
      views[side] = view;
      return {
        destroy: () => {
          if (views[side] === view) delete views[side];
        },
      };
    }),
    EditorView.domEventHandlers({
      scroll: (_event, view) => {
        follow(side, view);
        return false;
      },
    }),
  ];
  const trackers = { left: tracking('left'), right: tracking('right') };

  function pane(attrs: MergeViewAttrs, side: Side, reveal: number | undefined): m.Vnode {
    const merge = attrs.session;
    const file = merge.files[side];
    const state = file.state();
    const to: Side = side === 'left' ? 'right' : 'left';
    const hunk = reveal === undefined ? undefined : merge.hunks()[reveal];
    let selection: { from: number; to: number } | undefined;
    if (hunk !== undefined && state.status === 'ready') {
      const from = lineOffset(state.content, side === 'left' ? hunk.aStart : hunk.bStart);
      selection = { from, to: from };
    }
    const readOnly = merge.readOnly(side);
    return m('.fm-merge-pane', { 'data-side': side }, [
      m('.fm-merge-header', [
        m('span.fm-diff-name', attrs.names[side]),
        readOnly
          ? undefined
          : [
              m(
                'button.fm-merge-undo',
                {
                  type: 'button',
                  disabled: state.status !== 'ready' || !state.dirty,
                  onclick: () => {
                    const view = views[side];
                    if (view !== undefined) undo(view);
                  },
                },
                t('fileDiff', 'undo'),
              ),
              m(
                'button.fm-merge-save',
                {
                  type: 'button',
                  disabled: state.status !== 'ready' || !state.dirty || state.saving,
                  onclick: () => void file.controller.save(),
                },
                t('fileDiff', side === 'left' ? 'saveLeft' : 'saveRight'),
              ),
            ],
      ]),
      saveProblems(file),
      state.status !== 'ready'
        ? undefined
        : m(CodeMirrorEditor, {
            content: state.content,
            language: state.language,
            readOnly,
            ...(state.indentation === undefined ? {} : { indentation: state.indentation }),
            ...(selection === undefined ? {} : { selection }),
            extensions: [
              trackers[side],
              mergeSideExtension({
                side,
                hunks: merge.hunks(),
                current: merge.current(),
                label: t('fileDiff', side === 'left' ? 'copyToRight' : 'copyToLeft'),
                canCopy: !merge.readOnly(to),
                onCopy: (index) => {
                  merge.copy(to, index);
                  m.redraw();
                },
              }),
            ],
            onChange: (content) => {
              file.controller.setContent(content);
              m.redraw();
            },
            onCursorChange: (offset) => {
              const view = views[side];
              if (view === undefined || offset > view.state.doc.length) return;
              merge.cursorAt(side, view.state.doc.lineAt(offset).number - 1);
            },
            ...(readOnly ? {} : { onSave: () => void file.controller.save() }),
          }),
    ]);
  }

  return {
    view: ({ attrs }) => {
      session = attrs.session;
      const reveal = attrs.session.takeReveal();
      return m('.fm-merge', [pane(attrs, 'left', reveal), pane(attrs, 'right', reveal)]);
    },
  };
};
