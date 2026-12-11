# 0444 Background work never downloads cloud placeholders

Status: done
Priority: high
Subsystem: backend
Depends on: none

## Context
Files in iCloud Drive, OneDrive Files On-Demand or Dropbox can be placeholders whose contents
are only in the cloud; reading one makes the OS download it. Thumbnails read whole files, so a
grid view of a cloud photo folder downloaded every picture, and semantic indexing of an
enrolled cloud folder downloaded everything in it. Found while comparing with Arke, whose
previews never download online-only files.

## Acceptance Criteria
- `FileSystemProvider::is_online_only(location)` (default `false`); the local provider reports
  macOS `SF_DATALESS`, and Windows `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`,
  `FILE_ATTRIBUTE_RECALL_ON_OPEN` or `FILE_ATTRIBUTE_OFFLINE`.
- Thumbnails (files, folder covers, comics, audio art) return no thumbnail for a placeholder
  and never open it.
- Semantic reconciliation skips placeholders with the new skip reason `onlineOnly` ("Only in
  the cloud"), keeps anything indexed from them before, and does not count them as unreadable.
- Explicit opens (viewer, editor, copy, single-file OCR remediation) still read and download.

## Implementation Notes
- `crates/fm-vfs-local/src/online_only.rs` (pure flag checks, tested on every platform).
- `crates/fm-application/src/media/thumbnails.rs::refuse_online_only`.
- `crates/fm-knowledge/src/semantic_indexing.rs`, reconciliation loop.
- Tests: `a_photo_that_is_only_in_the_cloud_is_not_downloaded_for_a_thumbnail`,
  `files_that_are_only_in_the_cloud_are_skipped_not_downloaded`, `online_only::tests`.

## Agent Notes
- Not verified against a real iCloud Drive or OneDrive placeholder; the flags are the
  documented ones. Check on both platforms with a file set to "online only".
- Follow-up: task 0445.
