/** Ours and theirs of the current conflict above the editable result (task 0513). */
import { undo } from '@codemirror/commands';
import { type EditorView, ViewPlugin } from '@codemirror/view';
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import { CodeMirrorEditor } from '../editor/code-mirror-editor';
import type { ConflictSession } from './conflict-session';
import { lineOffset, saveProblems } from './merge-view';

export const ConflictView: FactoryComponent<{ readonly session: ConflictSession }> = () => {
  let view: EditorView | undefined;
  const tracker = ViewPlugin.define((created) => {
    view = created;
    return {
      destroy: () => {
        if (view === created) view = undefined;
      },
    };
  });

  const version = (title: string, lines: readonly string[], side: 'left' | 'right') =>
    m('figure.fm-conflict-version', { 'data-side': side }, [
      m('figcaption', title),
      m(`pre.fm-merge-changed-${side}`, lines.join('\n')),
    ]);

  return {
    view: ({ attrs: { session } }) => {
      const conflicts = session.conflicts();
      const index = session.current();
      const conflict = conflicts[index];
      const reveal = session.takeReveal();
      const state = session.target.state();
      const failure = session.failure();
      let selection: { from: number; to: number } | undefined;
      const revealed = reveal === undefined ? undefined : conflicts[reveal];
      if (revealed !== undefined && state.status === 'ready') {
        const from = lineOffset(state.content, revealed.start);
        selection = { from, to: from };
      }
      const button = (label: string, disabled: boolean, onclick: () => void, className = '') =>
        m(`button${className}`, { type: 'button', disabled, onclick }, label);
      const none = conflict === undefined;
      return m('.fm-conflicts', [
        m('.fm-diff-toolbar', [
          button(t('fileDiff', 'previousConflict'), none, () => session.go(-1), '.fm-diff-nav'),
          button(t('fileDiff', 'nextConflict'), none, () => session.go(1), '.fm-diff-nav'),
          m(
            'span.fm-diff-summary',
            { role: 'status' },
            none
              ? t('fileDiff', 'noConflicts')
              : t('fileDiff', 'conflictPosition', { current: index + 1, total: conflicts.length }),
          ),
          button(t('fileDiff', 'useOurs'), none, () => session.resolve('ours'), '.fm-use-ours'),
          button(
            t('fileDiff', 'useTheirs'),
            none,
            () => session.resolve('theirs'),
            '.fm-use-theirs',
          ),
          button(t('fileDiff', 'useBoth'), none, () => session.resolve('both'), '.fm-use-both'),
          button(
            t('fileDiff', 'undo'),
            state.status !== 'ready' || !state.dirty,
            () => {
              if (view !== undefined) undo(view);
            },
            '.fm-merge-undo',
          ),
          button(
            t('fileDiff', 'saveFile', { name: session.name }),
            state.status !== 'ready' || !state.dirty || state.saving,
            () => void session.target.controller.save(),
            '.fm-merge-save',
          ),
        ]),
        failure === undefined
          ? undefined
          : m('p.fm-field-error', { role: 'alert' }, t('fileDiff', 'failed', { message: failure })),
        conflict === undefined
          ? undefined
          : m('.fm-conflict-versions', [
              version(conflict.oursName || t('fileDiff', 'ours'), conflict.ours, 'left'),
              version(conflict.theirsName || t('fileDiff', 'theirs'), conflict.theirs, 'right'),
            ]),
        saveProblems(session.target),
        state.status !== 'ready'
          ? undefined
          : m('.fm-merge-pane.fm-conflict-result', [
              m(CodeMirrorEditor, {
                content: state.content,
                language: state.language,
                ...(state.indentation === undefined ? {} : { indentation: state.indentation }),
                ...(selection === undefined ? {} : { selection }),
                extensions: [tracker],
                onChange: (content) => {
                  session.target.controller.setContent(content);
                  m.redraw();
                },
                onSave: () => void session.target.controller.save(),
              }),
            ]),
      ]);
    },
  };
};
