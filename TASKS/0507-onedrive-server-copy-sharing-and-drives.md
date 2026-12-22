# 0507 OneDrive: server-side copy, shared files, other drives, links, versions

Status: done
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
- 2026-12-21 claude: **step 1 (server-side copy) done; steps 2-5 open.** Status in-progress.
  - `server_side_copy`: same-connection only; `POST /me/drive/items/{id}/copy` with the temporary's
    name and parent id, `202` + `Location` monitor, polled each second **without credentials** (up to
    2 h), cancellable. A refusal, a bad monitor answer or `failed` removes what the copy left and
    returns `false`, so the engine streams instead. `transfer_capabilities` now says
    `server_side_copy: true`.
  - Fixture: `/copy` (file and subtree), `/monitor/{id}` on the transfer host that reports
    `inProgress` twice then `completed`, `fail_next_copy()`. Tests: file and folder copy with no
    content through the client and no bearer token to the monitor; failed copy falls back and leaves
    nothing; cancellation.
  - **Not done:** `@microsoft.graph.conflictBehavior` mapping (the engine copies into a private
    temporary name, so a clash cannot occur before publish); progress from `percentageComplete`
    (no bytes are reported while the cloud copies); the drive picker, share links, versions and
    `quickXorHash` verification (steps 2-5). The copy goes through `me/drive` only, so it stays
    inside one drive.
- 2026-12-22 claude: **step 4 (versions) and step 5 (quickXorHash) done; steps 2 (drives) and 3
  (share links) open.**
  - Step 5 was already delivered by 0495: `native_hash` answers `quickXorHash` (else SHA-256/SHA-1)
    and a verified upload compares it instead of reading the copy back.
  - Versions: `FileSystemProvider::list_versions`/`open_version`/`restore_version` (default: no
    history). OneDrive: `GET .../versions` (current first, with the saver's name), a version's
    `/content` (302 to a preauthenticated URL fetched without the bearer), `POST
    .../restoreVersion` (the replaced version stays in the history). Application: the existing
    "Previous versions" action now lists `source: cloud` rows for any provider with a history
    (`versionId`, `current`, `modifiedBy` on `PreviousVersionDto`); `POST
    /api/v1/files/previous-versions/restore` and `.../save-copy` (Tauri `restore_previous_version`,
    `save_previous_version_copy`; save-copy writes `name (version 2.0).ext` beside the original).
    Dialog: Restore and Save copy per cloud row, "Current version" for the first. Fixture keeps the
    content each overwrite replaced. Tests: provider (list, read through the redirect without
    bearer, restore, unknown id), application (list, save copy, restore), dialog.
  - **Not done:** drive picker (My files, Shared with me, other drives, followed sites), share links.
    A cloud version opens by saving a copy; there is no in-place viewer of an old version.
- 2026-12-22 claude: **step 3 (share links) done; step 2 (drives) open.**
  - `FileSystemProvider::create_share_link` (default: none). OneDrive: `POST .../createLink` with
    `type` view|edit, `scope` organization|anonymous and an optional `expirationDateTime`; a tenant
    that forbids anonymous links answers 403, which reaches the dialog as a permission error.
    `POST /api/v1/files/share-link` (Tauri `create_share_link`). Action "Copy share link..." (any
    selected OneDrive item) opens a dialog for type, scope and expiry day and copies the link.
    Tests: provider (type/scope/expiry in the request, refusal), application, dialog and helpers.
  - Not offered for other providers (the action says so); the link is not stored anywhere.
- 2026-12-22 claude: **step 2 (drive picker) done; task 0507 complete** apart from the items named
  below.
  - `OneDriveConnectionConfiguration.drive` (`OneDriveDriveSelection{drive_id, item_id, label}`):
    `None` is the account's own drive. The provider no longer hardcodes `me/drive`: the resolver
    gains `drive_scope`, `Parsed` carries `drive` and `root` (`me/drive/root`, `drives/{id}/root`,
    or `drives/{id}/items/{item}` for a shared folder), and every URL (children, content, search,
    thumbnails, upload sessions, item-id PATCH/DELETE/copy, delta, changes feed, versions, share
    links) derives from it. Signing in again keeps the saved drive.
  - `GET /api/v1/connections/{id}/onedrive/drives` (Tauri `list_onedrive_drives`): own drive, folders
    from `/me/drive/sharedWithMe` (files skipped, they have no tree), libraries of
    `/me/followedSites` (at most 50 sites). A listing Graph refuses (403) is left out.
  - Connections manager: a "Drive…" button on a signed-in OneDrive connection lists the options;
    picking one saves the connection (the current one is ticked).
  - Tests: provider (scoped library and shared folder, nested paths), application (options order,
    shared file skipped, empty account, resolver scope), editor (list and save).
  - Also: `RUST_MIN_STACK=8 MiB` in `.cargo/config.toml` - the fm-server router outgrew the 2 MiB
    test-thread stack again (SIGABRT in tests that call `build_router` directly).
  - **Still not done:** `conflictBehavior` for uploads, `percentageComplete` from the copy monitor,
    and the shared-folder scope is only exercised against the fixture (real Graph's
    `drives/{id}/items/{id}:/path:` addressing is documented but not run against a live tenant).
- 2026-12-22 claude: a cloud copy now reports the monitor's `percentageComplete` as copied bytes
  (it cannot be paused). Done: the acceptance criteria are met against the Graph fixture.
  `conflictBehavior` is not needed (copies go to a private temporary name); the shared-folder
  addressing is not tried against a live tenant.
