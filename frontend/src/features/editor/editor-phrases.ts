/** The strings CodeMirror shows itself (dialogs, fold markers, announcements), translated. */
import { EditorState, type Extension } from '@codemirror/state';
import { t } from '../../i18n';

function phrases(): Record<string, string> {
  return {
    'Go to line': t('editor', 'goToLine'),
    go: t('editor', 'go'),
    close: t('editor', 'close'),
    Completions: t('editor', 'completions'),
    'Fold line': t('editor', 'foldLine'),
    'Unfold line': t('editor', 'unfoldLine'),
    'folded code': t('editor', 'foldedCode'),
    unfold: t('editor', 'unfold'),
    'Folded lines': t('editor', 'foldedLines'),
    'Unfolded lines': t('editor', 'unfoldedLines'),
    to: t('editor', 'rangeTo'),
  };
}

let cached: { readonly key: string; readonly extension: Extension } | undefined;

/** The same extension until the language changes: a new one redraws gutters and panels. */
export function editorPhrases(): Extension {
  const current = phrases();
  const key = JSON.stringify(current);
  if (cached?.key !== key) cached = { key, extension: EditorState.phrases.of(current) };
  return cached.extension;
}
