# 0446 Offline network shares fail fast and show the last known listing

Status: open
Priority: medium
Subsystem: backend
Depends on: 0102

## Context
Arke fails fast when a server is offline and shows the last known contents. In Procyon a
mounted share whose server is gone (0102) can block a listing for the OS timeout, and the pane
shows nothing useful meanwhile.

## Acceptance Criteria
- Listing a mounted network volume or remote provider has a bounded first-response time; past
  it the pane shows "Server not reachable" with Retry, without blocking other panes or the UI.
- The last successful listing of that folder (names, sizes, dates; no contents) is shown,
  clearly marked as stale with its time, read-only.
- The cached listing is bounded in size, stored with other per-user state, and dropped when the
  connection or mount is removed.
- Works the same in desktop and browser hosts.

## Implementation Notes
- Detect network volumes from the platform adapter's volume info; run the listing on a
  blocking thread with a deadline so a hung `readdir` does not hold a runtime worker.
