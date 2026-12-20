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

## Agent Notes
- 2026-12-20 claude: drafted from the OneDrive review. 0454 (cloud-only placeholders) and 0422/0424
  (photos) are separate.
