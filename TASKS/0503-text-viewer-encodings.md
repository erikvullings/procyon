# 0503 Text viewer and editor: encodings beyond UTF-8

Status: open
Priority: medium
Subsystem: frontend, backend, viewers
Depends on: none

## Context
The text viewer decodes with `new TextDecoder()` (UTF-8) in `file-viewer-controller.ts`, and
`text-windows.ts` cuts large-file windows on UTF-8 boundaries. UTF-16 files (Windows logs, `.reg`
exports, many CSVs from Excel) show as spaced-out garbage. Windows-1252/ISO-8859-x and Shift-JIS
files show replacement characters. A file manager's viewer has to show these. The workspace
already uses `encoding_rs`/`chardetng` in `fm-semantic-conversion`.

## Acceptance Criteria
- Encoding detection: BOM first (UTF-8, UTF-16 LE/BE, UTF-32), then UTF-16 without BOM by the
  zero-byte pattern, then `chardetng` on the first window. The detected encoding shows in the
  status bar and can be changed by the person (common list + search).
- Large-file windows are cut on character boundaries of the active encoding (UTF-16 code units,
  multibyte CJK), not UTF-8 only.
- Search in the viewer works in the file's encoding.
- The editor keeps the file's encoding and line endings on save, and offers "save as UTF-8".
- Line endings (LF/CRLF/CR) are shown and, in the editor, preserved.
- Tests: fixtures in UTF-16 LE with and without BOM, Windows-1252, Shift-JIS and a 2 GB UTF-16 file
  windowed correctly.

## Start here
- `frontend/src/features/preview/file-viewer-controller.ts` (`new TextDecoder()`).
- `frontend/src/features/preview/text-windows.ts` (window cuts on UTF-8 boundaries).
- Editor save path: `frontend/src/features/editor/file-editor-controller.ts` and the backend file
  editor service (`grep -rn "MAX_EDITABLE_FILE_BYTES" crates`).
- Encoding crates already in the workspace: `encoding_rs`, `chardetng` (used by
  `crates/fm-semantic-conversion`).

## Steps
1. Backend: add `detect_text_encoding(first_64k: &[u8]) -> DetectedEncoding { label, bom_len,
   confidence }`: BOM check (UTF-8, UTF-16 LE/BE, UTF-32), then UTF-16 heuristic (≥ 30 % zero bytes at
   even or odd offsets in the first 4 KiB), then `chardetng`. Expose it on the text window request
   response.
2. Text windows: decode on the backend with `encoding_rs` and send UTF-8 text plus the byte range;
   cut windows at character boundaries of the source encoding (`encoding_rs` decoder state).
3. Viewer status bar: encoding label with a picker (common list: UTF-8, UTF-16 LE, UTF-16 BE,
   Windows-1252, ISO-8859-1/2/15, Shift_JIS, EUC-KR, GB18030, Big5, KOI8-R); changing it reloads.
4. Line endings shown (LF/CRLF/CR/mixed).
5. Editor: remember the encoding and line endings at load; encode back on save; "Save as UTF-8".

## Verify
- Fixtures: UTF-16 LE with and without BOM, Windows-1252, Shift_JIS, and a generated 2 GB UTF-16 file
  (test marked `#[ignore]` for default runs) windowed correctly.
- `cargo nextest run -p fm-application text`; `pnpm --dir frontend exec vitest run
  src/features/preview`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the viewer review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
