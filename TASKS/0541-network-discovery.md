# 0541 Discover servers on the local network

Status: done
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
- 2026-12-22 claude: **0541 done.** Status done.
  - Setting `networkDiscoveryEnabled` (default off; Settings switch with a multicast warning, 8
    locales). `NetworkDiscoveryService` (`remote/network_service.rs`) starts the browser only when
    the host is allowed AND the setting is on, and drops it (leaving the multicast group) as soon
    as either turns off. Desktop is always allowed; the HTTP host only with `fm-server
    --enable-discovery` (`FM_SERVER_ENABLE_DISCOVERY`).
  - WS-Discovery: `remote/ws_discovery.rs` sends a `Probe` to 239.255.255.250:3702 every 30 s and
    parses `ProbeMatches` into port-less SMB entries, merged with mDNS records per host.
  - API: `GET /api/v1/network/hosts` (`available`, `enabled`, hosts with services and a
    connection pre-fill for SFTP/SSH/WebDAV), `POST /api/v1/network/mount` (runs `open smb://`,
    `explorer \\host` or `gio mount` for a host that is currently listed with an SMB service;
    anything else is a 400). Tauri commands `get_network_hosts`, `mount_network_host`; http, tauri
    and mock clients.
  - UI: the Favourites sidebar's Network block lists discovered hosts under the OS-mounted
    shares, one button per service (`NAS · SFTP`). SFTP/WebDAV open the connection editor on a new
    connection filled from the host, port and WebDAV path; SMB mounts through the OS. The client
    polls `getNetworkHosts` every 10 s with the volumes (and once at start), so a switched-off
    setting closes the multicast socket within 10 s.
  - Tests: browser event handling, in-process mDNS responder (skips where multicast is
    unavailable), WS-Discovery against a loopback responder (deduplicated), service gating, route
    gating and the refused mount, pane block, editor pre-fill (SFTP and WebDAV), polling.
  - **Manual check still needed** on real hardware (not run here): a NAS advertising SMB/SFTP on
    macOS (Bonjour), a Windows host on Windows (WS-Discovery; Windows may need "Network
    discovery" enabled in its firewall profile), and a Linux machine with Avahi running (without
    avahi-daemon nothing answers, and the app lists nothing). Known limits: AFP, NFS and plain
    SSH are listed but not actionable; IPv6-only hosts are not probed by WS-Discovery; no
    live push (poll interval 10 s); no per-interface selection.
