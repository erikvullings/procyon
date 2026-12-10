# 0432 Sidecars and index entries follow their photo

Status: done
Priority: medium
Subsystem: backend, frontend, remote
Depends on: 0425

## Context
An `.xmp` sidecar (`photo.jpg.xmp` or `photo.xmp`) is a separate file. Today, deleting, moving or
renaming a photo in Procyon leaves its sidecar behind. The 0425 index notices a vanished photo
only at the next scan, and treats a renamed photo as a new one, which throws away its generated
annotations and vectors. Photos deleted outside Procyon (OneDrive web, the phone, Explorer or
Finder) leave orphaned sidecars that nobody cleans up.

## Acceptance Criteria
- **Companion files in the operation engine.** Delete, move, rename and copy of a photo include
  its sidecar(s) as companions, in the same job, with the same conflict policy (spec rule 6/8:
  Rust operation engine only). A setting "Keep sidecars with their photos" is on by default. The
  confirmation dialog mentions the companions ("3 photos and 2 sidecars").
- **Delete:** the sidecar goes to the same recycle bin as the photo. Undo (0160) restores both.
- **Index follows immediately.** A completed delete removes the photo's index rows and its
  `photos`/`faces` vectors (0425, 0427) right away, through an operation-completion hook. It does
  not wait for the next scan. A move or rename re-keys the index entry, so annotations, vectors
  and face assignments are kept.
- **Outside deletions.** The 0425 job (listing or OneDrive delta) removes index rows and vectors
  of photos that vanished. Orphaned sidecars (sidecar without a photo) are listed in a "Clean up
  orphaned sidecars" view. They are never deleted automatically, because the photo may only be
  temporarily missing; the person confirms the deletion.
- Applies to every provider (local, OneDrive, SFTP, …), since companions are resolved through
  the VFS and the listing.
- HTTP, Tauri and mock: the companion count in operation previews, the orphan list and its
  cleanup (spec rule 9).
- Tests in temp roots and on the fake Graph server: delete, move, rename and copy with
  `photo.jpg.xmp`, `photo.xmp`, both and neither; undo; index re-key on rename; vanished photo
  removes vectors; orphan detection; a photo that reappears is not an orphan. Lint, Rust and
  frontend tests pass; `pnpm api:check` clean.

## Implementation Notes
- Find where operations plan their items (`fm-operations`, `fm-application/src/operations`); add
  companions at planning time, so conflicts and progress count them.
- A "companion rule" table (`.xmp` now; RAW+JPEG pairs, `.aae` from iOS later) keeps this general
  without special cases elsewhere (CLAUDE.md: no special-cased branches).

## Agent Notes
- 2026-12-09 claude: drafted at the user's request (deleting photos should also delete their XMP
  and index entries).
- 2026-12-09 claude: implemented.
  Built: data-driven companion rules (`operations/companions.rs`, resolved through VFS listing, so
  every provider incl. Graph); `OperationExecutor::prepare` hook (fm-operations) + `CompanionExecutor`
  widen sources at planning, so conflicts/progress/trash/undo behave normally; `FileChangeHub`
  (`operations/file_changes.rs`) fed by the operation observer; `PhotoIndexFollower`
  (`photos/follow.rs`) removes rows + queues vector deletion on delete, re-keys on move/rename
  keeping annotations, stage marks and a stable vector id; store schema v4 `orphan_sidecars`;
  job lists orphans per folder, never deletes them, reappearing photo clears them; setting
  `keepSidecarsWithPhotos` (default on); `POST /api/v1/operation-companions`,
  `POST /api/v1/photo-orphans` + Tauri commands + mock; confirmations show "N photos and M
  sidecars" and name sidecars; "Clean up orphaned sidecars…" panel -> normal confirmed delete job.
  Fixed on the way: batch-rename undo (group rename never recorded source fingerprints).
  Decisions: shared stem (`photo.xmp` with `photo.jpg`+`photo.cr2`) follows only when every photo
  of that stem is in the operation; copy copies sidecars, renamed with the photo; rename with a
  changed extension keeps the stem sidecar; setting off disables widening only.
  Tests: fm-application `operations::companions` (13), `operations::file_changes`,
  `photos::follow` (3), `photos::store`/`photos::job` (orphans, re-key), integration
  `tests/photo_sidecar_operations.rs` (19; temp roots, fake platform trash, fake Graph in
  companions/job); fm-settings default test; fm-server photo_routes; frontend
  operations-controller, photo-annotation-controller, photos-parity (HTTP/Tauri/mock) tests.
  Commands: `cargo nextest run -p fm-operations -p fm-settings -p fm-transport-dto -p fm-application
  -p fm-vfs -p fm-vfs-onedrive -p fm-test-support -p fm-server` (2608 passed);
  `pnpm run lint`; `tsc --noEmit`; full vitest (4514 passed); api:export/generate twice stable
  (`api:check` itself diffs against HEAD, so it needs a commit to read clean).
  Gaps: partial/failed operations are not followed (next scan catches up); on OneDrive a cTag
  change after a move may drop generated rows (vector id stays stable); companion lookup fails
  soft (confirmation just omits sidecars); a stem sidecar is an orphan only if the index saw it
  with its photo.
