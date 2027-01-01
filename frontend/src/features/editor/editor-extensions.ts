/** The editing aids of the code editor (task 0512). */
import {
  autocompletion,
  closeBrackets,
  closeBracketsKeymap,
  completeAnyWord,
} from '@codemirror/autocomplete';
import {
  bracketMatching,
  foldGutter,
  foldKeymap,
  indentOnInput,
  indentUnit,
} from '@codemirror/language';
import { gotoLine, highlightSelectionMatches } from '@codemirror/search';
import { EditorState, type Extension, Prec } from '@codemirror/state';
import {
  crosshairCursor,
  highlightWhitespace,
  keymap,
  rectangularSelection,
} from '@codemirror/view';
import type { Indentation } from './indentation';

export interface EditorPreferences {
  readonly autoCloseBrackets: boolean;
  readonly showWhitespace: boolean;
  readonly autocomplete: boolean;
}

export const DEFAULT_EDITOR_PREFERENCES: EditorPreferences = {
  autoCloseBrackets: true,
  showWhitespace: false,
  autocomplete: true,
};

// One provider: a new one on every reconfiguration would restart completion.
const documentWords = EditorState.languageData.of(() => [{ autocomplete: completeAnyWord }]);

// The editor reconfigures on every redraw, and a new fold gutter or completion each time would
// rebuild them under the person's hands: one set per combination of preferences.
const editing = new Map<string, Extension>();

export function editingExtensions(preferences: EditorPreferences): Extension {
  const { autoCloseBrackets, showWhitespace, autocomplete } = preferences;
  const key = `${autoCloseBrackets} ${showWhitespace} ${autocomplete}`;
  let extensions = editing.get(key);
  if (extensions === undefined) {
    extensions = buildEditingExtensions(preferences);
    editing.set(key, extensions);
  }
  return extensions;
}

function buildEditingExtensions(preferences: EditorPreferences): Extension[] {
  return [
    bracketMatching(),
    indentOnInput(),
    foldGutter(),
    EditorState.allowMultipleSelections.of(true),
    rectangularSelection(),
    crosshairCursor(),
    highlightSelectionMatches(),
    // Above the search keymap, where Mod-G is "find next" (F3 still is).
    Prec.high(keymap.of([{ key: 'Mod-g', run: gotoLine }])),
    keymap.of(foldKeymap),
    ...(preferences.autoCloseBrackets
      ? [closeBrackets(), Prec.high(keymap.of(closeBracketsKeymap))]
      : []),
    // Nothing is preselected: Enter at the end of a word must add a line, not swap the word for a
    // suggestion. Arrow down picks one.
    ...(preferences.autocomplete ? [autocompletion({ selectOnOpen: false }), documentWords] : []),
    ...(preferences.showWhitespace ? [highlightWhitespace()] : []),
  ];
}

export function indentationExtensions(indentation: Indentation): Extension[] {
  return [
    indentUnit.of(indentation.useTabs ? '\t' : ' '.repeat(indentation.width)),
    EditorState.tabSize.of(indentation.tabWidth),
  ];
}
