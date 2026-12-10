# 0428 Opt-in write-back of annotations (XMP sidecar first)

Status: open
Priority: low
Subsystem: backend, frontend, remote
Depends on: 0426, 0427, 0274

## Context
Child (e) of 0422. The local index is the source of truth; writing back is optional so other tools
and other machines can reuse the results. The sidecar travels with the photo, which is how a second
machine imports it (0425) instead of analysing again. Existing sidecars (from Lightroom, digiKam,
the Mac) must not be damaged.

## Acceptance Criteria
- **Opt-in, per selection, never bulk by default.**
- **XMP sidecar** (`.xmp`, `dc:description`, `dc:subject`, MWG face regions) uploaded next to the
  photo; originals untouched. This is the default target.
- **Merge, never overwrite.** If a sidecar exists, only fields that are missing are added; imported
  (`xmp`-sourced) values are kept; other namespaces and data from other tools are preserved
  byte-for-byte where untouched.
- **Embedded XMP** via 0274's writer (`crates/fm-application/src/media/image_metadata_edit.rs`);
  warn that cloud versions count against quota and the file is re-uploaded in full; disabled for RAW.
- **OneDrive `description` property** where Graph allows it (personal accounts; verify).
- **Round trip.** A written sidecar is re-imported by 0425 without change (no re-analysis, no
  churn in the change key beyond the sidecar's own).
- **Hosts.** Write-back command exposed by HTTP, Tauri and mock; generated code regenerated.
- Tests: temp roots and the fake Graph server (upload of a sidecar, merge into an existing one with
  foreign namespaces); `pnpm run lint` and relevant tests pass.

## Implementation Notes
- Uploads use the existing provider write path (`open_write_sized`), so throttling and resumable
  upload rules of 0110 apply.

- **Split into two runs (usage limit, 2026-12-10):** (A) backend: merge-preserving XMP sidecar
  writer, embedded-XMP via 0274 (RAW disabled), OneDrive `description` (verify), write-back jobs in
  the operation engine, DTOs, HTTP/Tauri/mock, generated client; (B) frontend: per-selection
  write-back UI with target choice and warnings, i18n, frontend tests.

## Agent Notes
- 2026-12-09 claude: split from 0422.
