# 0425 Photo annotation job, XMP import and image embeddings

Status: done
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
- 2026-12-09 claude (piece 2: image embeddings, `photos` collection, cleanup, text-to-image search;
  piece 3 = HTTP/Tauri/mock + frontend remains, Status stays open).
  **Built.**
  - *Worker (`fm-semantic-worker`, `fm-semantic-protocol`).* New IPC capability `PHOTO_VECTORS`
    (`PhotoVectorRequest{scope, request_id, oneof embed|delete|search|status}` -> `PhotoVectorResponse`;
    ids and bounded image bytes only, never paths; content <= 960 KiB, below the 1 MiB message
    ceiling). `photo_vectors.rs`: `PhotoVectorStore` (catalogue + Zvec), `PhotoVectorService`
    (embeds with the Gemma document-role provider `embed_media`, queries with the search-role text
    provider: one shared space), `photo_ipc.rs`: `WorkerPhotoBackend` trait + impl, server
    `with_photo_vectors`, client `WorkerClient::photo_vectors`. `developer_bundle` serves it only
    for a Gemma library with image embeddings enabled, so an E5 library does not advertise the
    capability (client sees `CapabilityUnavailable` -> `SemanticError::Unavailable`).
  - *Storage decision (user clarification: same semantic index, no second store).* Rows are in the
    worker's existing `catalog.sqlite` (`photo_vectors`: tenant, library, opaque id, vector BLOB;
    `photo_index_journal`; `photo_meta`; additive `CREATE TABLE IF NOT EXISTS` in
    `initialize_schema`, so `CATALOG_SCHEMA_VERSION` and the document collection are untouched). The
    vectors are in the catalogue, like document vectors in `vectors`, so the collection is derived
    and rebuildable. Zvec collection = `zvec-photos/` beside `zvec/`, same `ZvecStorage` (same
    schema, same single-writer lock file, same `migrate_vector_only_with` staged rebuild); its own
    version `PHOTO_COLLECTION_SCHEMA_VERSION = 1` in `photo_meta`, independent of `ZVEC_SCHEMA_VERSION`.
    Write protocol = catalogue + journal row in one transaction, then Zvec, then clear journal;
    `open` replays the journal (catalogue row decides upsert/delete), rebuilds when the collection
    is missing, has another schema version or its document count differs from the catalogue.
    Zvec reports deleting an absent key as `PartialWrite`, so normal deletes only send ids the
    catalogue held and replay uses the id scan. Search candidates are re-authorised against the
    catalogue. Added `ZvecStorage::document_count`. Photo `record_id = photo/<tenant>/<library>/<id>`,
    `root_id = "photos"`.
  - *App side (`fm-application/src/photos/`).* Index schema v2 (`store.rs`): `photo_vectors`
    (opaque id <-> location) and `pending_vector_deletes`; `vector_id(location)` = `photo-` +
    sha256(domain tag + uri). The annotation index stays app-side: it holds locations and names,
    which must not cross the worker boundary, and now maps location <-> opaque id. (Cleaner
    alternative, not migrated: none found that keeps paths out of the worker; the mapping could
    move into the semantic-library state later if a single app-side store is wanted.)
    `remove_under`/`prune_folder` move the removed photos' mappings into `pending_vector_deletes`
    in the same transaction as the row deletion; `begin_vector` (called before the embed is sent)
    clears a pending delete for the same id (re-included folder) and writes the mapping first.
    `vectors.rs`: `PhotoVectorBackend` trait + `SemanticPhotoVectors` (over `SemanticService`),
    `ImageEmbeddingStage` (id `image-embedding`, always needed; asks the backend first so an
    E5 library reads no photo; then `read_reduced_image_bounded(.., 768, ..)`, in-memory bytes;
    unavailable reason is the code `needs_gemma_image_library`, `REASON_NEEDS_GEMMA_IMAGE_LIBRARY`,
    not English text; after the embed it re-checks the mapping: an exclusion that arrived while the
    embedding was in flight gets its vector deleted again, stage returns `Cancelled`),
    `PhotoVectorService` (`drain_vector_deletes`, `reconcile_with_consent`, `search_text`),
    `PhotoExclusionCleanup` (observer). `PhotoAnnotationService::with_vectors(..)`: job start
    reconciles folders that lost consent and drains the queue, drains after each prune;
    `drain_vector_deletes()` public.
  - *Exclusion wiring.* `fm-knowledge/semantic_library.rs`: new `SemanticExclusionObserver`
    (`with_exclusion_observer`) called in `confirm_exclusion` right after consent revocation is
    committed. Chosen over a seventh `DeletionCategory`: categories are persisted in plans and
    path-free (occurrence ids), photo cleanup needs the folder location, and the plan/format change
    would touch every stored plan. The observer's work is durable (the queue lives in the photos
    index), resumable (drained at next job start, by `reconcile_with_consent`, or explicitly) and
    idempotent (ids leave the queue only after worker confirmation; deleting twice is harmless).
    A crash between commit and observer is covered by `reconcile_with_consent` (sweeps indexed
    folders against current consent).
  - *Search.* `PhotoVectorService::search_text(query, limit) -> Vec<PhotoSearchHit{location,
    score}>`: worker nearest photos (over-fetch x3), mapped to locations through the index
    (unmapped ids dropped), then filtered by *current* consent of the photo's folder.
  - *EXIF orientation.* `decode_reduced` applies `ImageDecoder::orientation()` (image 0.25.10)
    before the thumbnail, so reduced images are upright (embedding, later captions/faces).
  - *Throughput.* `PhotoJobProgress.stage_timings: Vec<StageTiming{stage, runs, total}>` (+ `mean()`,
    `serial_photos_per_hour()`); `fm-semantic-worker/tests/photo_throughput.rs` (gemma-probe)
    measures EmbeddingGemma 2 photos/hour on N synthetic 768 px JPEGs per backend (CPU, plus Metal
    with `gemma-metal` on macOS), warm-up excluded, one JSON line per backend on stderr; skips
    cleanly without `PROCYON_GEMMA_PROBE_MODEL_DIR`. **Not measured here: no checkpoint on this
    machine**, so the Windows/macOS photos/hour numbers acceptance item is still open.
  **Tests** (`PATH="$HOME/.cargo/bin:$PATH"`):
  `cargo nextest run -p fm-semantic-worker --features zvec photo` (13: put/search/scope isolation,
  delete idempotent + unknown ids, replace, rebuild after lost collection / other schema version /
  catalogue disagreement, journal replay after crashed put and crashed delete, stale candidate not
  returned, size/media bounds, cancellation, IPC embed/search/status/delete by opaque id, no
  capability without a backend); `cargo nextest run -p fm-semantic-worker --features gemma-native
  --test photo_throughput` (2, skips without model);
  `cargo nextest run -p fm-application photos::` (store: opaque ids, exclusion queues exactly its
  vectors + idempotent, vanished queues, id<->location, v1->v2 migration; reduced: orientation 1/3/6/8
  and no-EXIF; vectors: job embeds once under opaque ids + timing + rerun skips, E5 unavailable with
  reason code reading no image while XMP still imports, search best-first with locations, E5 search
  unavailable, consent at query time before cleanup, exclusion cleans annotations+vectors and is
  idempotent, failed cleanup resumes, vanished photo, reconcile after missed exclusion, exclusion
  during an in-flight embedding (gated backend), out-of-order completion, and the real
  `SemanticLibraryService::confirm_exclusion` with the observer).
  **Deviations / gaps.** (1) "Knowledge search" is not fused: results are a distinct typed
  `PhotoSearchHit` (photo location + score, a different type from document evidence, so mixed
  results cannot be confused), but document-evidence and photo hits are not merged into one ranked
  list; piece 3's DTO needs a tagged union, and rank fusion (scores of different spaces are not
  comparable; RRF as in knowledge retrieval) is a follow-up. (2) Unavailable reason is a code in a
  `String` (`StageError::Unavailable(String)` is piece 1's type); piece 3 maps the code to an
  i18n message. (3) Reduced image over 960 KiB (PNG with alpha) is refused by the worker -> stage
  failure; no re-encode. (4) `modified_at_ms` is sent as 0 (not in `StageContext`). (5) EXIF
  orientation is applied to decoded JPEG/PNG/WebP; a RAW's orientation lives in the RAW's EXIF, not
  in its embedded preview JPEG, so RAW previews are not rotated. (6) Cross-process lock for the
  *app-side* index is still SQLite locking (piece 1 gap 3); the worker side has the Zvec writer lock.
  **Seams for piece 3.** Compose: `SemanticPhotoVectors::new(semantic_service, SemanticScope{tenant
  "device-local", library id})` -> `Arc<dyn PhotoVectorBackend>`; `PhotoVectorService::new(store,
  backend, consent)`; stages `vec![Arc::new(ImageEmbeddingStage::new(store, backend))]` into
  `PhotoAnnotationService::new(..).with_vectors(vectors)`; register
  `PhotoExclusionCleanup::new(store, vectors)` with
  `SemanticLibraryService::with_exclusion_observer`. Expose: `PhotoAnnotationService::{start,
  progress, failures, cancel, record, drain_vector_deletes}`, `PhotoVectorService::search_text(query,
  limit<=200)`; progress fields `stage_runs`, `stage_timings`, `photos_per_hour`,
  `estimated_remaining`, `unavailable_stages[].reason` (code `needs_gemma_image_library`).
  Consent must come from the active library's policy (`PolicyConsent`).
  **Release gate.** This changes the `fm-semantic-worker` closure (crate source + `fm-semantic-protocol`
  proto), so the desktop release gate will require a refreshed Gemma candidate: pushing to `main`
  starts `release-semantic-components.yml` automatically; then `pnpm run release:preflight` prints the
  `resign-gemma-candidate.mjs --qualification-run <id>` command. Not run here.
- 2026-12-09 claude (piece 3: composition, hosts, frontend, gaps; Status done, deviations below).
  **Built.**
  - *Composition (`fm-application/src/photos/capability.rs`, `service/photos.rs`).* `PhotoComposition`
    resolves a `PhotoCapability` lazily (keyed by data root + library id; nothing is built at
    `FileManagerService` construction; `ensure_photo_cleanup` only resolves when the photos dir
    exists): `ImageEmbeddingStage`, `PhotoAnnotationService::with_vectors`, `PhotoVectorService`,
    `SemanticPhotoVectors`, `PhotoExclusionCleanup` registered via the new
    `SemanticLibraryService::register_exclusion_observer` (idempotent; the desktop library is rebuilt,
    so it is re-attached on use). Consent is live (`folder_status`). `FileManagerService` has one-line
    delegations: `start_photo_job`, `estimate_photo_job`, `photo_job_progress`, `photo_job_failures`,
    `cancel_photo_job`, `photo_record`, `exclude_photo_folder`, `search_photos`. DTO mapping in
    `photos/host.rs`; DTOs in `fm-transport-dto/src/photos.rs`. No library or data root gives the typed
    rejection `photosUnavailable`; a `Unavailable` search gives `photoSearchUnavailable`
    (`fm-knowledge/src/rejection.rs`, translated in all 8 locales).
  - *Gaps closed.* (1) OneDrive `/delta`: `FileSystemProvider::changes_since` (default `Ok(None)`),
    `fm-vfs-onedrive/src/changes.rs` (token baseline, paged feed, 410 -> `reset`), the pure
    `photos/delta.rs` planner (order independent: present beats deleted; rename = remove + walk) and the
    `Feed::{Listing, Baseline, Incremental}` flow in `job.rs`; token and folder-id map persisted
    (schema v3) only when the run was not cancelled/failed; expired token, unknown folder or root change
    falls back to a full walk with a fresh baseline; other providers keep listing + `list_revisions`.
    (2) Pre-run estimate (`photos/estimate.rs`): dry listing (bounded by `MAX_ESTIMATE_PHOTOS`), time
    from stage history (schema v3 `stage_history`), else a sample of stages lacking history; the panel
    asks the person to confirm. (3) Oversized reduced images re-encode (`fit_jpeg`: quality 85/70/55/40,
    then shrink) below the worker's 960 KiB. (4) RAW preview orientation read from the RAW's IFD0.
    (5) `modified_at_ms` reaches the embed through `PhotoTarget`. (6) `UnavailableReason` enum
    (`NeedsGemmaImageLibrary`, `Other(String)`) replaces the string code end to end.
  - *Hosts (rule 9).* HTTP (`apps/fm-server/src/routes/photos.rs`, thin): `POST /api/v1/photo-jobs`,
    `POST /photo-estimates`, `GET /photo-jobs/{jobId}`, `GET /photo-jobs/{jobId}/failures?offset&limit`,
    `POST /photo-jobs/{jobId}/cancel`, `POST /photo-records`, `POST /photo-exclusions`,
    `POST /photo-searches`. Tauri commands `start_photo_job`, `estimate_photo_job`, `get_photo_job`,
    `get_photo_job_failures`, `cancel_photo_job`, `get_photo_record`, `exclude_photo_folder`,
    `search_photos` (both invoke lists). Client: new `PhotosClient` (`frontend/src/api/client/
    photos-client.ts`) in `FileManagerClient`; http, tauri and `MockPhotosClient` implement
    `estimatePhotoJob`, `startPhotoJob`, `getPhotoJob`, `getPhotoJobFailures`, `cancelPhotoJob`,
    `getPhotoRecord`, `excludePhotoFolder`, `searchPhotos`. `api:export` + `api:generate` run twice:
    byte-identical.
  - *Frontend.* `features/photos/`: Meiosis slice `panels.photoAnnotationState`; controller (estimate,
    confirm, poll, cancel, close); panel "Annotate photos in this folder…" (action
    `client.annotatePhotos`, tools category, shown in the folder context menu) with XMP versus generated
    counts, progress, measured photos/hour, ETA, unavailable-stage notice (i18n for
    `needsGemmaImageLibrary`), failures list, cancel. "Photos" tick in the knowledge search pane swaps in
    `PhotoSearchPanel` (thumbnails through `getThumbnail`; opens the photo in the other pane). Photo hits
    are `PhotoHit{kind:'photo'}`, never mixed with evidence. `PhotoRecordView`/`PhotoRecordSection` in the
    image info panel of the viewer (description, tags, people, XMP/generated badge). Strings in
    en, nl, de, fr, es, it, pt, pl.
  **Tests.** `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-application -p fm-knowledge -p fm-vfs
  -p fm-vfs-onedrive -p fm-transport-dto -p fm-server -p fm-test-support`: 2468 passed. Notable:
  `fm-vfs-onedrive tests/provider.rs` (delta baseline then changes, pages out of order + deletes before
  adds, expired token -> reset), `photos/delta.rs` (11 planner tests), `photos/job.rs` (incremental
  listing, out-of-order delta with deletes, expired token, unknown folder, local provider has no feed
  state, stage history, 4 estimate tests), `photos/reduced.rs` (oversized PNG, tight limit, RAW
  orientation), `photos/store.rs` (v3 migration, delta state), `service/photos.rs` (lazy construction,
  full job + search + exclusion cleanup through the library observer, unconsented folder refused, E5
  unavailable codes, no library), `apps/fm-server/tests/photo_routes.rs` (typed rejections, unknown job).
  Frontend: `pnpm --dir frontend exec vitest run` 4509 passed (`features/photos/*.test.ts`,
  `api/client/photos-parity.test.ts`, i18n coverage); `tsc --noEmit` clean; `pnpm run lint` clean.
  **Acceptance review.** Incremental scan (delta + cTag / path+size+mtime, sidecar key): met. XMP import,
  provenance, gap filling, cross-device test: met (piece 1). Stage 1 embedding, E5 unavailable with a
  reason code: met. Vectors in a separate Zvec collection of the semantic index, results tagged as photos:
  met. Reduced-image fallback without a size cap (temp file, limits, RAW preview, orientation,
  oversize re-encode): met. Local index and exclusion: met. Budgets and progress with photos/hour and
  ETA: met. Hosts + api check: met. Tests/lint: met.
  **Documented deviations.** (a) *Windows/macOS photos/hour numbers are not measured*: no Gemma
  checkpoint here. The harness exists (`fm-semantic-worker/tests/photo_throughput.rs`), the estimate
  before a first run is built (history, else a timed sample) and the panel shows the rate measured on
  the user's own machine. Record numbers here when run on hardware. (b) *Search is not fused with
  document search*: photos have their own mode and type (rank fusion of scores from different spaces is
  a follow-up). (c) The server (browser) host has no semantic data root unless one is configured, so it
  reports `photosUnavailable`; the mock serves fixtures. (d) Cross-process safety of the app-side index
  is SQLite locking only (piece 1 gap 3).
