# 0514 Folder compare: Unicode and case matching, DST shifts, moved files

Status: in-progress
Priority: medium
Subsystem: backend, frontend, comparison
Depends on: 0495

## Context
Folder comparison and sync (0075, 0161, 0255) pair entries by their exact name string
(`HashMap<String, EntrySummary>` in `fm-comparison/src/engine.rs`) and treat timestamps within 2 s as
equal. Real comparisons break on:
- **Unicode normalisation.** macOS stores names decomposed (NFD) on many volumes and in SMB/NFS
  exports; Linux, Windows and most servers use NFC. `Café.txt` on a Mac and on a NAS show as one
  left-only and one right-only file, and a sync copies it again.
- **Case.** Comparing a case-insensitive volume (APFS default, NTFS) with a case-sensitive one (Linux,
  S3) pairs `Readme.md` and `README.md` as two different files.
- **Daylight-saving shifts.** FAT/exFAT store local time; files copied before a DST change show
  exactly one hour apart and are all marked newer/older. Many sync tools offer "ignore 1-hour
  differences".
- **Moves and renames** appear as a delete plus an add, so a sync copies data that is already there.

## Acceptance Criteria
- Names are paired by a key that applies NFC normalisation always, and case folding when either side
  is case-insensitive (provider/volume capability, overridable). Pairs whose names differ only in
  form or case are shown as matched, with a "name differs" marker and an optional "rename to match"
  sync action.
- Options: timestamp tolerance (default 2 s), "ignore exact 1-hour differences".
- In content or hash mode, unmatched left-only and right-only files with the same size and hash are
  reported as **moved/renamed**; sync can apply a move instead of copy+delete.
- Hash mode uses provider-native hashes where they match (0495) instead of reading both sides.
- Tests: NFD vs NFC names, case-only differences across a case-sensitive pair, a 3600 s offset, a
  moved file detected by hash.

## Start here
- `crates/fm-comparison/src/engine.rs` (pairs by exact name in a `HashMap<String, …>`).
- `crates/fm-comparison/src/model.rs` (`TIMESTAMP_TOLERANCE_SECONDS` = 2, line 82).
- Sync plan: `frontend/src/features/comparison/sync-plan-dialog.ts`, `comparison-controller.ts`.

## Steps
1. Add `fn pair_key(name: &str, case_insensitive: bool) -> String` = NFC normalisation
   (`unicode-normalization` crate) then, if case-insensitive, Unicode case folding (`to_lowercase` is
   acceptable; record the choice). Use it for map keys; keep the original names in the pair.
2. Case sensitivity per side: from the provider/volume capability (`case_sensitive: Option<bool>`;
   local macOS/Windows default false, Linux/S3/SFTP true); option to override in the compare dialog.
3. Pairs whose original names differ get a `name_differs` flag; the sync plan offers "rename to
   match".
4. Options: `timestamp_tolerance_seconds` (default 2) and `ignore_exact_hour_shift` (treat a
   difference of exactly 3600 ± tolerance as equal).
5. Moved/renamed detection (content or hash mode only): group unmatched left-only and right-only
   files by (size, hash); one-to-one matches become `Moved { from, to }`; the sync plan applies a move
   instead of copy + delete.
6. Use provider native hashes (0495) when both sides offer the same algorithm.

## Verify
- Tests: NFD vs NFC names paired; `Readme.md`/`README.md` paired when one side is case-insensitive and
  not paired when both are sensitive; 3600 s offset ignored only with the option; moved file detected.
- `cargo nextest run -p fm-comparison`; `pnpm --dir frontend exec vitest run src/features/comparison`;
  `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the compare review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **name pairing and timestamp rules done in the engine; moves, native hashes, UI open.** Status in-progress.
  - Entries are paired by NFC-normalised name (always) and lower-cased name when case is ignored;
    `ComparisonOptions.case_insensitive: Option<bool>` (`None` = a local side on macOS/Windows).
    A second name of one side that folds onto the same key keeps its exact spelling, so neither is
    lost. The path shown is the left side's spelling.
  - `TimestampRules { tolerance_seconds (2), ignore_hour_shift }` through `classify_with_rules`;
    an exact one-hour difference (within the tolerance) counts as equal only with the option.
  - Tests: NFD vs NFC names pair; `README.md`/`Readme.md` pair only with case ignored; hour shift
    ignored only with the option; model tests for tolerance and hour shift.
  - **Not done:** the options are not in the HTTP/Tauri request DTOs or the compare dialog (the
    coordinator passes the defaults); the `name_differs` marker and the "rename to match" sync
    action; moved/renamed detection by (size, hash) and a move in the sync plan; provider-native
    hashes (needs the 0495 `native_hash`); per-provider case sensitivity capability.
- 2026-12-21 claude: **the options now travel through the request.** `StartComparisonRequestDto`
  gained `caseInsensitive`, `timestampToleranceSeconds` and `ignoreHourShift` (OpenAPI, client,
  Tauri pass-through, `startComparison(criteria, options?)` in the controller); the coordinator
  maps them to `ComparisonOptions`. Test: `README.md`/`Readme.md` pair with the case option and
  stay apart without it.
  - **Still open:** no UI sets them (the compare action starts with defaults; a compare dialog or
    settings entry is needed); `name_differs` marker and "rename to match"; moved/renamed
    detection; native hashes (0495); per-provider case sensitivity.
