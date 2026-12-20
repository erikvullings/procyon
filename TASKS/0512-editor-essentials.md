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

## Start here
- `frontend/src/features/editor/code-mirror-editor.ts` (extension list ~260–300).
- `frontend/src/features/editor/editor-language.ts` (eager language imports).
- Editable limit: `MAX_EDITABLE_FILE_BYTES` in `crates/fm-application/src/files/file_editor.rs`.
- `frontend/package.json` (CodeMirror packages).

## Steps
1. Add to the extension list: `bracketMatching()`, `closeBrackets()`, `indentOnInput()`,
   `foldGutter()` + `foldKeymap`, `rectangularSelection()`, `crosshairCursor()`,
   `EditorState.allowMultipleSelections.of(true)`, `drawSelection()`, `autocompletion()` (words in the
   document), `highlightSelectionMatches()`, and a go-to-line command (Ctrl/Cmd+G → `gotoLine`).
   Settings: auto-close brackets, show whitespace (`highlightWhitespace()`), autocomplete.
2. Add packages `@codemirror/lang-python`, `lang-rust`, `lang-cpp`, `lang-java`, `lang-go`,
   `lang-css`, `lang-html`, `lang-sql`, `lang-yaml`; map extensions to them; remove the legacy modes
   they replace.
3. Make `editor-language.ts` return `() => Promise<LanguageSupport>` per language with dynamic
   `import()`; the editor loads the language before setting the content.
4. Indentation detection: scan the first 1 000 lines; pick tabs vs spaces and width (2/4/8) by
   majority; set `indentUnit`.
5. `.editorconfig`: backend reads the chain of `.editorconfig` files up to `root = true` for the file
   (small parser in `crates/fm-application/src/files/editorconfig.rs`); returns `indent_style`,
   `indent_size`, `end_of_line`, `insert_final_newline`, `trim_trailing_whitespace`, `charset`; the
   editor applies them (charset via 0503).
6. Make the editable limit a setting `editor.max_file_mb` (default 20); warn above 5 MB.

## Verify
- `pnpm --dir frontend exec vitest run src/features/editor`
- `cargo nextest run -p fm-application editorconfig`
- `pnpm build` and check that unused languages are separate chunks; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the editor review. Syntax colours per theme are in 0511.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
