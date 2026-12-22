# 0541 Discover servers on the local network

Status: in-progress
Priority: low
Subsystem: backend, frontend, remote
Depends on: none

## Context
Adding a connection means knowing the host name or IP address. Finder's and Explorer's "Network"
sections show NAS boxes, printers' shares and other computers automatically. Procyon's Go menu has
Servers/Cloud/Network sections (0144), but nothing fills the Network part from the network itself.
Native SMB (0111) is open and frozen; SMB shares are reached through OS mounts today.

## Acceptance Criteria
- Off by default (it sends multicast); when on, browse mDNS/DNS-SD for `_smb._tcp`, `_sftp-ssh._tcp`,
  `_ssh._tcp`, `_webdav._tcp`/`_webdavs._tcp`, `_afpovertcp._tcp`, `_nfs._tcp`, and WS-Discovery for
  Windows hosts.
- Found services appear under Network with their advertised name, host and port, deduplicated per
  host. Choosing one pre-fills a new connection (SFTP/WebDAV) or, for SMB, mounts it through the OS
  (`open smb://` on macOS, `\\host\share` on Windows, `gio mount` on Linux) until 0111 lands.
- The list updates live as services come and go; nothing is stored until the person saves a
  connection.
- Desktop host only; the browser host shows the server's own network view only if the server
  operator enables it.
- Tests with a fake mDNS responder; manual notes for a NAS on macOS, Windows and Linux.

## Start here
- Go menu sections: `TASKS/0144-volumes-and-go-menu-sections.md` and its code (search `Network` in
  `frontend/src/features/navigation/` and `favourites/`).
- Connection editor: `frontend/src/features/connections/connection-editor.ts`.

## Steps
1. Setting `network.discovery_enabled` (default false); explain in the setting that it sends
   multicast on the local network.
2. Backend `crates/fm-application/src/remote/discovery.rs` using `mdns-sd`: browse `_smb._tcp`,
   `_sftp-ssh._tcp`, `_ssh._tcp`, `_webdav._tcp`, `_webdavs._tcp`, `_afpovertcp._tcp`, `_nfs._tcp`;
   collect name, host, port, TXT (`path=` for WebDAV). Emit add/remove events.
3. WS-Discovery for Windows hosts: send a `Probe` to 239.255.255.250:3702 and parse `ProbeMatch`
   (only host names; mark as SMB).
4. Network section lists hosts with service icons, deduplicated per host.
5. Choosing an SFTP/WebDAV service opens the connection editor pre-filled; choosing SMB mounts
   through the OS (`open smb://host/` on macOS, `explorer \\host` on Windows, `gio mount smb://host/`
   on Linux) and opens the mount in a pane.
6. Desktop host only; the HTTP host hides the section unless the server sets `--enable-discovery`.

## Verify
- Tests with a fake mDNS responder (mdns-sd can advertise in-process).
- `cargo nextest run -p fm-application discovery`; `pnpm api:check`; `pnpm --dir frontend exec vitest
  run src/features/navigation`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **pure discovery model done; browsing and UI open.** Status in-progress.
  - New `fm-application/src/remote/discovery.rs` (re-exported as `network_discovery`): `ServiceKind`
    with the seven DNS-SD types and `from_service_type`; `DiscoveredService`; `group_by_host`
    (one entry per host ignoring case and trailing dot, duplicates dropped, a port-less
    WS-Discovery match completed by a later mDNS record); `parse_probe_match` (XAddrs of a
    WS-Discovery answer, any namespace prefix, IPv4/IPv6); `connection_prefill` (SFTP/SSH and
    WebDAV with the `path` TXT record, default ports); `os_mount_command` (macOS `open smb://`,
    Windows `explorer \\host`, Linux `gio mount`, refusing host strings with odd characters).
    6 tests.
  - **Not done:** the actual browsing (`mdns-sd` is not a dependency yet, nothing is sent on the
    network), the WS-Discovery probe socket, the `network.discovery_enabled` setting, the events
    and Network section, the connection editor pre-fill, running the mount command, the
    HTTP-host `--enable-discovery` switch, tests with a fake mDNS responder, manual NAS notes.
- 2026-12-22 claude: **live mDNS browsing done; app wiring open.** Status in-progress.
  - New `fm-application/src/remote/network_browser.rs` (re-exported as `network_browser`) on
    `mdns-sd` 0.23: `NetworkBrowser::start()` browses the seven `ServiceKind::BROWSED` types on
    one daemon (one reader thread per type), `hosts()` returns `group_by_host` of the live map,
    drop shuts the daemon down. `apply_event` (pure) turns `ServiceResolved`/`ServiceRemoved`
    into map changes keyed by full name. Only `start()` sends multicast.
  - Tests: resolved service recorded/removed, two services of one host grouped once, unknown
    types ignored, and an in-process responder found by the browser over real multicast. That
    last test returns early (passes) when the machine has no multicast loopback, so it proves the
    path only where multicast works.
  - **Not done:** the `network.discovery_enabled` setting (and its settings UI text), starting and
    stopping the browser from it, the DTO/endpoint/Tauri command/three client adapters to list
    hosts, live updates (a poll or an event), the Network section entries and icons, the
    connection-editor pre-fill, running the OS mount command, the HTTP-host `--enable-discovery`
    switch, the WS-Discovery probe socket, manual NAS notes for macOS/Windows/Linux.
