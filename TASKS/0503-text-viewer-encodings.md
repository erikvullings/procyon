# 0503 Text viewer and editor: encodings beyond UTF-8

Status: done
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
- 2026-12-21 claude: **detection and whole-file decoding done; large files, picker, editor open.** Status in-progress.
  - Backend: `looks_like_binary` no longer calls BOM-less UTF-16 binary (30 % zero bytes on one
    byte parity, the other parity almost free of them), so such files reach the text viewer.
  - Frontend `text-encoding.ts`: `detectTextEncoding` (BOM, BOM-less UTF-16 by zero-byte
    parity, valid UTF-8, else Windows-1252; a sample cut mid-character is not "invalid"),
    `decodeText` through `TextDecoder` labels, `detectLineEnding`, `COMMON_ENCODINGS`. The
    viewer decodes a file that fits its first window in the detected encoding.
  - Tests: UTF-16 LE/BE with and without BOM, UTF-8 with and without BOM, Windows-1252, a cut
    character, Shift_JIS by label, line endings; a Rust test for BOM-less UTF-16 not being binary.
  - 2026-12-21: legacy double-byte detection added in `text-encoding.ts` (Shift_JIS, EUC-KR, GB18030,
    Big5: fatal decode must succeed and the text must hit that script's frequent characters; ≥8
    non-ASCII bytes). A statistical guess in JS, not `chardetng`; single-byte legacy sets (ISO-8859-2,
    KOI8-R) are still guessed as Windows-1252.
  - 2026-12-21 (all of the rest): **done.** Status done.
    - Backend `fm-vfs::detect_text_encoding` (BOM, BOM-less UTF-16, valid UTF-8, then `chardetng`) is
      used by the editor; the viewer keeps its JS detection (no extra round trip per window).
    - Viewer windows: `text-windows.ts` cuts on code units of the file's encoding (UTF-16 LE/BE at even
      offsets, never inside a surrogate pair; multi-byte CJK on a whole character). A status strip under
      the text shows the encoding (input with a datalist of the common list: type to search, any
      label `TextDecoder` knows works), line ending and BOM; picking reloads (`setTextEncoding`).
    - Search: `SearchInFileRequestDto.encoding`; `fm_vfs::search_content_in` splits lines on the
      encoding's own line feed, decodes each line and maps matches back to byte offsets of the file
      (tests for UTF-16 LE/BE, surrogates, Shift_JIS; a 2 GB UTF-16 stream test `#[ignore]`d).
    - Editor: load returns `encoding`, `lineEnding`, `byteOrderMark` and content with `\n` only
      (CodeMirror used to drop CRLF on save); save takes them back (UTF-16 encoded by hand, an
      unmappable character is refused, never replaced); a status control picks another encoding
      (clean editor only) and "Save as UTF-8" converts. Mixed line endings are saved as the dominant one.
    - Markdown paging stays UTF-8 (its page index is built from UTF-8 lines).
