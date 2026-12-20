# 0512 Editor essentials: brackets, folding, multiple cursors, modern parsers

Status: open
Priority: medium
Subsystem: frontend, editor
Depends on: none

## Context
The in-app editor (0099) uses CodeMirror 6 with a minimal extension set: line numbers, history,
active line, search/replace, line wrap, JSON lint/format, Markdown preview and link actions. Missing
are features people expect from any code-aware editor, and CodeMirror ships all of them:
`bracketMatching`, `closeBrackets`, `indentOnInput`, `foldGutter`/`foldKeymap`,
`rectangularSelection`/`crosshairCursor` and `allowMultipleSelections`, `autocompletion` (words in
the document), `highlightSelectionMatches`, go to line, and visible whitespace. Also:
- Most languages use **legacy stream modes** (Python, Rust, Go, C/C++/Java via `clike`, CSS, SQL,
  YAML, shell). They colour tokens but give no syntax tree, so no folding by structure, worse
  indentation and coarse highlighting. Lezer parsers exist: `lang-python`, `lang-rust`, `lang-cpp`,
  `lang-java`, `lang-go`, `lang-css`, `lang-html`, `lang-sql`, `lang-yaml`.
- All language modes are imported eagerly in `editor-language.ts`, so every one is in the bundle
  before the first file opens.
- Indentation style is not detected, and `.editorconfig` is only recognised as a file type, not
  applied.
- Files above 3 MB (`MAX_EDITABLE_FILE_BYTES`) cannot be edited; CodeMirror handles far larger
  documents.

## Acceptance Criteria
- The extensions above, on by default, each with a setting where a preference is common (auto-close,
  whitespace display, autocomplete).
- Lezer parsers replace the legacy modes listed; legacy modes stay only where no parser exists.
  Languages load with dynamic `import()` on first use.
- Indentation detected from the file (tabs vs spaces, width); `.editorconfig` in the file's folder
  chain applied (`indent_style`, `indent_size`, `end_of_line`, `insert_final_newline`,
  `trim_trailing_whitespace`, `charset` with 0503).
- The editable limit becomes a setting (default 20 MB), with a warning above 5 MB.
- Tests: bracket matching and folding in a Python and a JSON file; `.editorconfig` with 2-space
  indent applied; the editor chunk no longer contains unused languages (bundle check).

## Agent Notes
- 2026-12-20 claude: drafted from the editor review. Syntax colours per theme are in 0511.
