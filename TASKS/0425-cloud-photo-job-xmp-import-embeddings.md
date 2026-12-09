# 0425 Photo annotation job, XMP import and image embeddings

Status: open
Priority: medium
Subsystem: backend, frontend, semantic, remote
Depends on: 0424, 0415, 0273

## Context
Child (b) of 0422. The job skeleton everything else plugs into: an incremental, cancellable scan of a
consented folder, a local index with per-field provenance, import of existing XMP, and the first
stage (image embeddings). Users often have photos already tagged on another machine (for example
on a Mac) whose `.xmp` sidecars were uploaded with them. Those must be reused so a second machine
(Windows) does not analyse everything again. Reading them is cheap: a sidecar is a few KB, and
embedded XMP is in the header already read by 0273's reader (`crates/fm-metadata/src/image_tags.rs`).

## Acceptance Criteria
- **Incremental scan.** An annotation job (cancellable, resumable, on the 0415 `JobRegistry` in
  `crates/fm-application/src/files/job_registry.rs`) walks a consented folder. On OneDrive it uses
  `/delta` and keys results on item id + `cTag`; elsewhere on path + size + mtime. Unchanged photos
  are skipped. The change key also includes the sidecar's key, so a changed sidecar re-imports.
- **XMP import before analysis.** For each photo, an `.xmp` sidecar next to it (any provider,
  including OneDrive) or embedded XMP (0273's reader) seeds the index: `dc:description`
  (caption), `dc:subject` / `lr:hierarchicalSubject` (tags), MWG face regions
  (`mwg-rs:Regions`: names and boxes), and `Iptc4xmpExt:PersonInImage` names. Every field records
  its source, `xmp` or `generated`.
- **Gap filling only.** Stages run only for fields still missing (captions: 0426; faces: 0427).
  Generated values never replace `xmp` values. Image embeddings still run (XMP has none).
- **Cross-device example (explicit test).** Fake Graph with a photo plus a sidecar that has a
  description and tags: the job imports them and makes zero caption model calls for that photo; a
  photo without a sidecar is still processed.
- **Stage 1: image embedding.** Fast, all photos first, optional, separately resumable. Reduced
  images come from 0424 (`read_reduced_image`), in memory.
- **Local index is the source of truth.** Captions, tags, names, embeddings, provenance and change
  keys are stored under the semantic-data root with the existing consent and exclusion rules;
  excluding a folder removes its derived data.
- **Search: text-to-image** through image embeddings, via the existing knowledge search.
- **Budgets.** Bounded concurrency and bytes per photo; Graph throttling honoured
  (`send_with_retry`); progress shows photos/hour and estimated remaining time.
- **Hosts.** The job (start, progress, cancel) and image search are exposed by HTTP, Tauri and mock
  (spec rule 9); `pnpm api:export && pnpm api:generate`, `pnpm api:check` clean.
- Tests in temp roots and against the fake Graph server; no real account. `pnpm run lint`,
  relevant `cargo nextest` and frontend tests pass.

## Implementation Notes
- Image embedding model choice belongs in `fm-semantic-components` as an optional managed
  component; no default before measuring. The worker gets bounded bytes plus opaque ids, never
  paths (worker boundary rule).
- Sidecar names: `photo.jpg.xmp` and `photo.xmp` are both common; check both, prefer the first.
- Related: 0170 (perceptual duplicates) can reuse the embeddings; 0276 (map) can use the Graph
  `photo`/`location` facets without a download.
- Consider listing the sidecar from the folder listing already walked (no extra request).

## Agent Notes
- 2026-12-09 claude: split from 0422; XMP import added per user request.
