# 0514 Folder compare: Unicode and case matching, DST shifts, moved files

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the compare review.
