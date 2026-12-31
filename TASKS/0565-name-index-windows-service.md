# 0565 Windows name index from the NTFS MFT, as an optional service

Status: open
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
