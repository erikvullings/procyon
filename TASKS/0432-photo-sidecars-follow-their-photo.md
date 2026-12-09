# 0432 Sidecars and index entries follow their photo

Status: open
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
