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
- **Stage 1: image embedding with EmbeddingGemma 2.** Fast, all photos first, optional,
  separately resumable. Reduced images come from 0424 (`read_reduced_image`), in memory. The
  embedding uses the existing semantic worker's EmbeddingGemma 2 image path
  (`crates/fm-semantic-worker/src/gemma_*`), which shares one vector space with text, so text
  queries find photos. No separate image model (CLIP/SigLIP) is added. The stage needs a Gemma
  library. On an E5 library it is reported as unavailable, with the reason, and the job still
  imports XMP and indexes captions and tags as text.
- **Vectors in the semantic index.** Photo vectors go in a separate, dedicated Zvec collection
  (e.g. `photos`), with their catalogue rows in the existing SQLite catalogue, and follow the same
  rebuild, journal and exclusion rules as document vectors. No new vector store. Results say they
  are photos.
- **Reduced-image fallback without a fixed size cap.** For providers without native previews,
  replace 0424's 25 MB `MAX_SOURCE_BYTES` limit for this job. Local files are read in place.
  Remote files are streamed to a temporary file that is always deleted afterwards (also on error
  and cancel; leftovers from a crash are cleaned up at start). Decoding is bounded by pixel and
  allocation limits (e.g. `image::Limits`), not by file size. RAW and HEIC use their embedded
  JPEG preview when there is one, so the whole RAW file is never decoded. The read is
  cancellable. The grid thumbnail keeps its own cap.
- **Windows throughput.** Measure photos per hour with EmbeddingGemma 2 on CPU (Windows/Linux)
  and Metal (macOS) on a sample set. Show the estimate before a first full run, and record the
  numbers in Agent Notes. GPU on Windows/Linux is task 0430.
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
- Image embeddings use EmbeddingGemma 2 (user decision 2026-12-09): it is already the opt-in
  Gemma model of the semantic index and embeds images in the text space. The worker gets bounded
  bytes plus opaque ids, never paths (worker boundary rule). Check how PDF page images reach
  the Gemma image path (`pdf_images_consented`, `ingestion.rs`) and reuse that message shape.
- Captions (0426) come from a vision *chat* model, not from the embedding model. On an E5 library,
  caption text is still embedded and searchable; only visual search and similar photos need Gemma.
- Sidecar names: `photo.jpg.xmp` and `photo.xmp` are both common; check both, prefer the first.
- Related: 0170 (perceptual duplicates) can reuse the embeddings; 0276 (map) can use the Graph
  `photo`/`location` facets without a download.
- Consider listing the sidecar from the folder listing already walked (no extra request).

## Agent Notes
- 2026-12-09 claude: split from 0422; XMP import added per user request.
- 2026-12-09 claude: per user: EmbeddingGemma 2 instead of a separate image model; vectors in a
  dedicated Zvec collection of the semantic index; temp-file fallback replaces the 25 MB cap.
- 2026-12-09 claude (piece 1 of 3: XMP import, annotation index, job skeleton, bounded reduced
  image; pieces 2 = Gemma image embeddings + Zvec `photos` collection + text-to-image search and
  3 = HTTP/Tauri/mock + frontend remain, so Status stays open).
  **Built.**
  - `fm-metadata/src/xmp_import.rs`: `parse_xmp(bytes) -> Result<PhotoAnnotations, XmpError>`,
    `parse_embedded_xmp(image_bytes)`; description (x-default alt, else first), tags
    (`dc:subject`), hierarchical tags (`lr:hierarchicalSubject`), MWG regions (name, type,
    normalised centre box; pixel units normalised through `stDim`), `PersonInImage`. Namespace-URI
    matching (any prefix), attribute and element forms, long (`rdf:Description`) and short
    (`parseType=Resource`) region bodies; size, depth and region caps; typed errors, no panics.
    `image_tags::xmp_packet` became `pub(crate) embedded_xmp_packet`.
  - `fm-vfs`: `FileSystemProvider::list_revisions` (default `Ok(None)`) + `EntryRevision`;
    `fm-vfs-onedrive` implements it as `id:cTag` per child (`DriveItem.c_tag`; fixture emits `cTag`
    and has `GraphFixture::update_file`, same id, new cTag).
  - `fm-application/src/photos/` (re-exported from `lib.rs`): `model.rs` (`PhotoRecord`,
    `Sourced<T>`, `FieldSource::{Xmp, Generated}`, `PhotoChangeKey{photo, sidecar}`,
    `GeneratedFields`), `store.rs` (`PhotoAnnotationStore`, SQLite at
    `<semantic-data root>/photos/annotations.sqlite`, `user_version` migration, WAL + busy timeout),
    `scan.rs` (listing -> photos + sidecars, order independent, `photo.jpg.xmp` before `photo.xmp`,
    case-insensitive, key = `rev:<id:cTag>` or `stat:<size>:<mtime ms>`), `stage.rs`
    (`AnnotationStage` trait, `ImportXmpStage`), `reduced.rs`
    (`read_reduced_image_bounded`), `job.rs` (`PhotoAnnotationService` on the 0415 `JobRegistry`,
    `PhotoConsent`/`PolicyConsent`, `PhotoJobProgress`, `estimate_throughput`).
  - Provenance: `apply_xmp` replaces all earlier `xmp` rows and drops generated rows of fields the
    XMP now supplies; `apply_generated` skips any field that has `xmp` rows. Photo changed
    (own key) drops generated rows and all stage-done marks; only sidecar changed clears just the
    XMP stage. Stage-done marks are what make a restarted job resume (a stage that was "not needed"
    is not marked, so a later XMP change re-evaluates it).
  - Job: consent checked per folder (an excluded subtree is not entered), listing walked fully per
    folder, vanished photos pruned (`removed`), `buffer_unordered(concurrency)` per folder,
    stage failures recorded per photo (not marked done, retried next run), `Unavailable(reason)`
    reported once and the stage skipped for the run, stale `photo-*.part` temp files removed at
    start. Progress: discovered/skipped/processed/failed/xmp_imported/removed, per-stage runs,
    photos/hour and estimated remaining (pending = discovered - done, so it grows while the walk
    still discovers).
  - Reduced image: provider preview first, then local file in place, else stream to a
    `TempFile` (Drop deletes: also on error/cancel); decode via `image::Limits{max_alloc}` plus a
    header pixel check (`ReducedImageLimits{max_pixels 200 MP, max_alloc 1 GiB}`); RAW/HEIC (not
    JPEG/PNG/GIF/WebP/ICO by magic) cut the largest embedded JPEG out of the file by streaming
    marker walk (progressive aware), file never held in memory. Grid path (`read_reduced_image`,
    25 MB cap) untouched.
  **Tests** (all `PATH="$HOME/.cargo/bin:$PATH"`): `cargo nextest run -p fm-metadata xmp_import`
  (11: Lightroom/digiKam/darktable fixtures, alternatives, attributes vs elements, merged
  descriptions, invalid regions, BOM, malformed/too large/too deep, embedded);
  `cargo nextest run -p fm-vfs -p fm-vfs-onedrive list_revisions` (default none; id+cTag changes
  with content; 205-entry paging); `cargo nextest run -p fm-application photos::` (45): `scan`
  (sidecar before/after photo, both names, case, sort, keys), `store` (observe transitions,
  provenance rules, faces, structural exclusion incl. `trip` vs `trip2`, prune, reopen, newer
  schema), `reduced` (file > 25 MB in place, pixel and alloc limits, RAW embedded preview, no
  preview, remote temp file deleted on success/failure/mid-stream cancel, provider thumbnail,
  stale cleanup, JPEG marker walker), `job` (cross-device test on the fake Graph with the sidecar
  listed first: counting caption stage runs for `plain.jpg` only; unchanged rerun skipped;
  changed sidecar re-imported then captioned; real `SemanticLibraryPolicy` exclusion; resume after
  cancel; unavailable/failing stage; malformed sidecar; vanished photo; temp cleanup; concurrency
  bound; throughput maths).
  **Deviations / gaps.** (1) No OneDrive `/delta` yet: OneDrive is walked by listing +
  `list_revisions` (id+cTag) compared with the index. The existing delta in `fm-vfs-onedrive/src/
  delta.rs` is a coalesced "changed" signal for `watch` and the fixture's delta only serves
  `token=latest`; an item-level delta needs id->path tracking and a fixture enumeration. Piece 2/3
  or a follow-up can add a `changed_since` provider method. (2) The index is not wired into
  `FileManagerService` or the real semantic-library exclusion plan (`DeletionCategory` is a fixed
  enum in `fm-semantic-library`): call `PhotoAnnotationService::exclude_folder` from the exclusion
  cleanup in `fm-knowledge/src/semantic_library.rs`. (3) Not a file lock: concurrency between
  processes relies on SQLite locking, not the library `LibraryLock`/journal. (4) Index root is
  `<data_root>/photos`, beside `library` and `library-gemma` (model independent); consent must come
  from the active library's policy via `PolicyConsent`. (5) EXIF orientation is not applied to
  reduced images; embedded preview of HEIC works only when the file carries a JPEG. (6) Rename =
  new photo (keyed by location URI); the OneDrive item id is inside `PhotoChangeKey.photo`
  (`rev:<id>:<cTag>`) if piece 2 wants rename-stable vector ids.
  **Seams.** Piece 2: implement `AnnotationStage` (`id() = "image-embedding"`, `is_needed` always
  true, `run` calls `read_reduced_image_bounded(providers, &ctx.photo.location, 768, limits,
  ctx.temp_dir, ctx.cancellation)`, sends bytes + opaque photo id to the worker, returns
  `StageOutput::Nothing`; `StageError::Unavailable("needs an EmbeddingGemma 2 library")` on E5) and
  pass it in `PhotoAnnotationService::new(.., stages, ..)`. Photo key = `Location.uri`
  (`PhotoRecord.location`); catalogue rows live in `photos/annotations.sqlite` (add tables with a
  `user_version` 2 migration). Exclusion/vanish cleanup returns the removed `Vec<Location>`
  from `remove_under`/`prune_folder` (`exclude_folder` on the service; the job reports `removed`),
  so the Zvec `photos` collection delete must follow those lists (extend the service with a sink
  trait). Piece 3: endpoints/commands for `start(root)`, `progress(id)`, `failures(id, offset,
  limit)`, `cancel(id)`, `record(photo)`, `exclude_folder`; DTOs from `PhotoJobProgress`,
  `PhotoRecord`; the throughput estimate before a first run needs a dry listing (not built).
