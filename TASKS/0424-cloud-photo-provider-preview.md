# 0424 Provider-level reduced images and OneDrive thumbnails

Status: done
Priority: medium
Subsystem: backend, remote
Depends on: 0110, 0134

## Context
Child (a) of 0422. Annotating cloud photos must not download originals. Microsoft Graph serves
resized copies (`/me/drive/root:/{path}:/thumbnails?select=c1280x1280`), typically 150–300 KB instead of
5–30 MB. Today the grid thumbnail service (`crates/fm-application/src/media/thumbnails.rs`,
`read_source_bytes` → `read_whole_file`) downloads the full image for every tile, and
`crates/fm-vfs-onedrive/src/graph.rs` has no thumbnail call. This task adds the provider capability
and the OneDrive implementation; later children (0425–0428) consume it.

## Acceptance Criteria
- **Provider-level reduced image.** A VFS capability returns a bounded, downscaled image:
  `FileSystemProvider::read_preview(entry, PreviewRequest, cancellation)` (default method:
  unsupported) plus `ProviderCapabilities::NATIVE_PREVIEW`. OneDrive implements it with Graph
  thumbnails. `Ok(None)` means "this item has no reduced copy".
- **Fallback in the application layer.** Other providers, and items without a reduced copy, read the
  bytes and downscale them with `fm-metadata` (`generate_image_preview`). Bytes stay in memory.
  `reduced_image_support` reports `Provider` or `FullFileFallback`, and `ReducedImage.source` says
  which path ran, so callers know when a fallback reads a full file.
- **Secrets and throttling (Graph).** The thumbnail URL is a bearer secret: fetched without
  `Authorization`, never logged, never in an error. Graph calls use `send_with_retry` (429/503 with
  `Retry-After`). Cancellation interrupts requests and body streaming.
- **Bounded bytes.** `max_edge` is clamped to `MAX_PREVIEW_EDGE`; the response is capped at
  `max_bytes` (Content-Length check and streaming cap); non-image content types are refused.
- **Grid reuse.** The existing grid thumbnail service uses the provider preview for supported image
  extensions, so the file grid no longer downloads full OneDrive images.
- Tests: fake Graph server (no real account); every case above plus no-thumbnail, missing item,
  folder. `cargo nextest` on touched crates and clippy `-D warnings` pass.

## Implementation Notes
- `crates/fm-vfs/src/preview.rs` (`PreviewRequest`, `ProviderPreview`), `capabilities.rs`,
  `provider.rs`; `crates/fm-vfs-onedrive/src/preview.rs`; fixture `GraphFixture::set_thumbnail`;
  `crates/fm-application/src/media/preview.rs`.
- fm-vfs does not depend on fm-metadata (layering), so the fallback lives in fm-application.
- The thumbnail URL is on another host by design (not `same_origin_family`); the HTTP client never
  follows redirects, so the bearer cannot leave the Graph host.
- No HTTP/Tauri endpoint: the existing thumbnail endpoint flows through the changed path, so host
  parity is automatic.

## Agent Notes
- 2026-12-09 claude: split from 0422.
- 2026-12-09 claude: done. Added `FileSystemProvider::read_preview` (default: unsupported) +
  `ProviderCapabilities::NATIVE_PREVIEW` (fm-vfs `preview.rs`), OneDrive Graph-thumbnail
  implementation (`fm-vfs-onedrive/src/preview.rs`: authenticated `thumbnails?select=c{N}x{N}`, then
  an unauthenticated fetch of the pre-authenticated URL; 404/410 on that URL and an empty set give
  `Ok(None)`), `fm_metadata::generate_image_preview(bytes, max_edge)`, and in fm-application
  `read_reduced_image` / `reduced_image_support` (`ReducedImageSource::{Provider,
  FullFileFallback}`). `ThumbnailService` now asks the provider first for supported image
  extensions, so OneDrive grid tiles no longer download originals.
  Tests: `crates/fm-vfs/tests/provider_contract.rs` (default unsupported, request clamp);
  `crates/fm-vfs-onedrive/tests/provider.rs` (`read_preview_*`: bytes + no bearer on transfer host,
  edge clamp, no thumbnail, missing item/root, 429 Retry-After, byte bound, non-image,
  cancellation); `crates/fm-metadata/src/thumbnail.rs` (preview edge); `crates/fm-application/src/
  media/preview.rs` (support per provider, provider path with no original download, full-file
  fallback, local fallback, grid thumbnail via provider). Command: `cargo nextest run -p fm-vfs -p
  fm-vfs-onedrive -p fm-metadata -p fm-application -p fm-test-support` (1725 passed); clippy
  `-D warnings --all-targets` on the four crates clean.
  Limits: fallback reads whole files up to `MAX_SOURCE_BYTES` (25 MB; larger photos/RAW fail as not
  found); the fallback ignores the cancellation token (existing `read_whole_file`); Graph's custom
  `cWxH` size support is per the docs, not verified against a live account; no HTTP/Tauri endpoint
  (0425 adds the job surface).
