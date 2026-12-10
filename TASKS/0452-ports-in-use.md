# 0452 Ports in use, with the owning process and a stop action

Status: open
Priority: medium
Subsystem: cross-cutting
Depends on: 0058

## Context
During development a port is often already taken and it is hard to tell by which service.
A panel listing listening ports with their process, and a way to stop it, saves a trip to
`lsof -i` / `netstat -ano` / Task Manager.

## Acceptance Criteria
- A "Ports" panel lists listening TCP (and optionally UDP) sockets: local address and port,
  protocol, process id, process name, command line, user, start time; filter by port or name.
- Refreshes on demand and on a short interval while visible.
- Actions: copy, reveal the executable in a pane, open the process's working folder, open
  `http://localhost:<port>` for HTTP-looking ports, and stop the process (graceful terminate,
  then force after a timeout), each stop confirmed with the process name and command line.
- Processes of other users or the system are listed read-only; stopping them is not offered.
- macOS via `proc_pidinfo` / `libproc` socket info; Windows via `GetExtendedTcpTable` /
  `GetExtendedUdpTable`; Linux via `/proc/net/tcp*` and `/proc/<pid>/fd`.
- In the browser host the panel shows the server machine's ports and stopping is disabled
  unless the server runs with local, authenticated, same-user authority; this is stated in the UI.

## Implementation Notes
- A platform adapter capability (`fm-platform-*`), a service in `fm-application`, DTOs, routes
  and Tauri commands as thin delegation (spec §3).
- Stop is a job with an audit-log entry, like other destructive actions.
