# 0565 Windows name index from the NTFS MFT, as an optional service

Status: blocked
Priority: medium
Subsystem: backend
Depends on: 0564

## Context
Third part of 0441. Reading the MFT and USN journal needs admin rights; the owner chose an
optional background service (design as in Arke, AGPL-3.0: copy no code).

## Acceptance Criteria
- Opt-in service, installable and removable, reading names, parents, size, time and kind only.
- Follows changes from the USN journal, rebuilds when the journal was truncated.
- Only the installing user can query it; tested on a Windows machine.

## Agent Notes

2026-12-31 claude: **blocked, no code.** Needs the owner:
- `unsafe` Windows calls (`DeviceIoControl` with `FSCTL_ENUM_USN_DATA` / `FSCTL_READ_USN_JOURNAL`);
  0565 is not among the tasks where new `unsafe` is allowed.
- A dependency to run as a service (`windows-service`), or our own service FFI.
- A Windows machine to test. CI's Windows runner is elevated and could run volume tests after a push.
Plan when allowed: enumerate and follow in the service, feed `NameIndex` through its table, query
over an owner-only named pipe (as `fm-semantic-worker` does).

2026-12-31 claude: **written, not run on Windows.** Owner allowed the narrow `unsafe` and
`windows-service`. `apps/fm-name-service` (`install`, `uninstall`, `console`), code in
`crates/fm-name-index/src/ntfs/`; all `unsafe` in `ntfs/windows.rs`. The app asks the pipe after its
own folder index and before Windows Search.

- Names come from the file records (`FSCTL_GET_NTFS_FILE_RECORD`, every hard link), not
  `FSCTL_ENUM_USN_DATA`; the journal only says which records to read again, at each question.
- Size and time are not kept: a search reads them from disk anyway.
- Not persisted: a volume is listed again after a restart, on its first search, which walks.
- The answer is filtered while impersonating the asking account.
- Limits: no change journal (usual on extra data volumes) means not covered; none is created. A file
  whose attribute list is stored outside its record keeps names it lost until the results are checked.
- Not in the release or installers; no Settings entry.
- To close: run `cargo nextest run -p fm-name-index the_service` elevated on Windows (CI does after a
  push to `main`), and try install, search and uninstall on a real machine.

- 2026-12-31 claude: the elevated service test (`the_service_finds_files_and_follows_the_journal`)
  passed on CI's `windows-latest` (run 53015905978, ca64ebec). Still to try on a real machine:
  install, search from the app, uninstall.
