# 0507 OneDrive: server-side copy, shared files, other drives, links, versions

Status: open
Priority: medium
Subsystem: backend, remote, frontend
Depends on: none

## Context
The OneDrive provider is solid on listing, delta change feeds, resumable uploads and reduced
previews, but:
- `SERVER_SIDE_COPY` is off, so copying within one OneDrive downloads and re-uploads every byte.
  Graph's `POST /items/{id}/copy` copies in the cloud and returns a monitor URL.
- Only `me/drive` (and a SharePoint library configured as the default drive) is reachable.
  "Shared with me", other drives of the account, and SharePoint sites/libraries the person can
  access are not.
- No share links (`createLink`), no version history (`/versions`, restore), no way to see the
  OneDrive recycle bin.
- Verification re-downloads instead of comparing `quickXorHash` (see 0495).

## Acceptance Criteria
- Same-drive copy through `/copy` with the monitor polled for progress; conflict behaviour mapped
  (`@microsoft.graph.conflictBehavior`); falls back to streaming across drives or accounts.
- A drive picker per connection: My files, Shared with me (`/me/drive/sharedWithMe`, with remote
  item resolution), other drives (`/me/drives`), followed SharePoint sites and their libraries.
- "Copy share link" (view/edit, organisation/anyone as the tenant allows, expiry) on files and
  folders.
- Versions: list, open an older version, restore.
- Uploads verify with `quickXorHash`.
- Graph fixture tests for copy with monitor, shared item listing and createLink.

## Start here
- `crates/fm-vfs-onedrive/src/provider.rs` and the Graph fixture server in that crate's tests.
- Connection/drive model: `crates/fm-connections/src/configuration.rs`.

## Steps
One PR each.
1. Server-side copy: `POST /drives/{d}/items/{id}/copy` with `parentReference` and
   `@microsoft.graph.conflictBehavior` (`fail` by default, mapped from the conflict choice); poll the
   `Location` monitor URL every second for `percentageComplete`; advertise `SERVER_SIDE_COPY` for
   same-drive copies only. Fixture: monitor that completes after 3 polls.
2. Drives: a drive picker per connection listing My files, Shared with me
   (`GET /me/drive/sharedWithMe`, resolve `remoteItem` to its drive and item), `/me/drives`, and
   followed sites `GET /me/followedSites` → `/sites/{id}/drives`. Locations encode the drive id.
3. Share links: action "Copy share link" → `POST /items/{id}/createLink` with `type` (view|edit),
   `scope` (organization|anonymous as allowed), optional `expirationDateTime`; copy `link.webUrl`.
4. Versions: `GET /items/{id}/versions`; open a version (`/versions/{vid}/content`); restore
   (`POST /versions/{vid}/restoreVersion`).
5. quickXorHash verification for uploads (implements 0495's `native_hash`).

## Verify
- Graph fixture tests per step; `cargo nextest run -p fm-vfs-onedrive`; `pnpm api:check`;
  `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the OneDrive review. 0454 (cloud-only placeholders) and 0422/0424
  (photos) are separate.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
