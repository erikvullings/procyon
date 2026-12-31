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
