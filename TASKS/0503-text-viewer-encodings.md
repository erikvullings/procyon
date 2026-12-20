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

## Agent Notes
- 2026-12-20 claude: drafted from the viewer review.
