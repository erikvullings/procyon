# 0422 Annotate cloud photos without downloading originals

Status: open
Priority: medium
Subsystem: backend, frontend, semantic, remote
Depends on: 0110, 0273, 0274

## Context
Most of the user's photos live on OneDrive (0110). The goal: a local vision LLM describes each
photo and names the people in it, and the results are searchable. The originals must not be
downloaded, so the SSD does not fill up.

Two facts make this cheap:
- Vision models resize input to about 768–1024 px anyway. Microsoft Graph serves resized copies
  (`/drive/items/{id}/thumbnails`, `large` or a custom size such as `c1280x1280`), typically
  150–300 KB instead of 5–30 MB. Process them in memory; never write them to disk.
- Graph listings already carry the `photo` facet (date taken, camera) and `location`. Basic EXIF
  needs no download at all.

A vision LLM cannot know who people are; asked, it invents names. Naming needs a separate face
pipeline: detect faces, embed them, cluster them, and let the person label clusters. Known names
are then passed into the caption prompt. Face embeddings are biometric data and stay local.

Image embeddings (CLIP/SigLIP-style) are a third, independent signal. They give text-to-photo
search, similar photos and cheap zero-shot tags, but no descriptions or names. Captions, embedded
with the existing text model (E5), give better search on specifics.

**Split into 0424–0428** (parent task; these criteria are the overall definition of done, each
is delivered by the child named in brackets): 0424 provider preview, 0425 job + XMP import +
image embeddings, 0426 captions, 0427 faces + people UI, 0428 write-back.

Existing XMP sidecars are an input, not only a write-back target: a photo tagged on one machine
(a Mac) whose `.xmp` was uploaded with it must be reused on another (Windows), not analysed again.

## Acceptance Criteria
- **Provider-level reduced image.** [0424] A VFS capability (e.g. `read_preview(location, max_edge)`)
  returns a bounded, downscaled image. OneDrive implements it with Graph thumbnails; other
  providers fall back to reading the bytes plus `fm-metadata::thumbnail`. Bytes stay in memory.
  The capability is reported, so callers know when a fallback would read a full file.
- **Incremental scan.** [0425] An annotation job (cancellable, resumable, in the operation engine or the
  0415 job registry) walks a consented folder. On OneDrive it uses `/delta` and keys results on
  item id + `cTag`; elsewhere on path + size + mtime. Unchanged photos are skipped.
- **Import before analysis.** [0425] When a photo has an `.xmp` sidecar next to it (any provider,
  including OneDrive; the sidecar is tiny) or embedded XMP readable from the bounded header read
  (0273's reader), its `dc:description` (caption), `dc:subject`/`lr:hierarchicalSubject` (tags),
  MWG face regions (`mwg-rs:Regions`: names and boxes) and person names
  (`Iptc4xmpExt:PersonInImage`) seed the local index. The source is recorded per field (`xmp` vs
  `generated`).
- **Gap filling only.** [0425, 0426, 0427] Each stage runs only for the missing fields. A photo with
  a description skips captioning; named face regions skip face naming, but detection and embedding
  may still run so the regions join clusters and named regions seed labels that propagate to
  unnamed faces. Image embeddings still run (XMP has none). Generated values never replace
  `xmp`-sourced ones.
- **Cross-device.** [0425] A second machine imports what the first produced and generates nothing
  again; explicit test: fake Graph with photo + sidecar gives zero model calls for photos that
  already have a description. A changed sidecar is re-imported (the change key includes the
  sidecar's key).
- **Stages, each optional and separately resumable:** [1: 0425, 2: 0427, 3: 0426]
  1. image embedding (fast, all photos first);
  2. face detection + face embedding + clustering;
  3. caption by the configured vision LLM role (fm-llm already sends images to Ollama and
     OpenAI-style endpoints), prompt includes labelled names for detected faces and the
     photo-facet date/location. Prioritised: favourites, then newest.
- **Local index is the source of truth:** [0425; faces 0427] captions, tags, face boxes, cluster ids and names, keyed
  as above, stored under the semantic-data root with the existing consent and exclusion rules
  (folder exclusion removes derived data, including faces).
- **People UI:** [0427] list face clusters with sample crops; name, merge, split and reject clusters; names
  apply to all members. Naming is never automatic.
- **Search:** [captions 0426, images 0425, names 0427] captions and names are searchable through the existing knowledge search; text-to-image
  search through image embeddings; "photos with Anna" through face labels.
- **Write-back, opt-in, per selection, never bulk by default:** [0428] Write-back merges into an
  existing sidecar, adding only missing fields and preserving everything else byte-for-byte.
  - XMP sidecar (`.xmp`, `dc:description`, `dc:subject`, MWG face regions) uploaded next to the
    photo — originals untouched. Default write-back target.
  - Embedded XMP via 0274's writer — warn that cloud versions count against quota and the file
    is re-uploaded in full; disabled for RAW.
  - OneDrive `description` property where Graph allows it (personal accounts; verify).
- **Budgets:** [0424 bytes/throttling; 0425 concurrency/progress; 0426, 0427] bounded concurrency and bytes per photo; Graph throttling honoured (existing
  `send_with_retry`); progress shows photos/hour and estimated remaining time.
- [0425–0428] All three hosts (HTTP, Tauri, mock) expose the job, the people UI and search (spec rule 9).
- [every child] Tests in temp roots and against a fake Graph server; no real account. `pnpm run lint`,
  relevant `cargo nextest` and frontend tests pass; `pnpm api:check` clean.

## Implementation Notes
- Thumbnails: `crates/fm-metadata/src/thumbnail.rs` (0134) for the fallback path;
  `crates/fm-vfs-onedrive/src/graph.rs` has no thumbnail call yet. Graph thumbnail URLs are
  pre-authenticated like `downloadUrl` — treat them as bearer secrets (see the 0110 note in
  `graph.rs`).
- Model choice (image embedding, face detector/embedder, captioning model) belongs in
  `fm-semantic-components` as optional managed components; no default before measuring on a
  sample set. Face models must have a licence that allows local, non-commercial-only use at
  minimum; record the licence.
- The worker boundary rule holds: Procyon sends bounded bytes plus opaque ids; the worker never
  sees paths or crawls.
- Related: 0170 (perceptual duplicates) can reuse the image embeddings; 0276 (images on a map) can
  use the photo facet's location without a download.
- Probably too large for one PR. Suggested split: (a) preview capability + OneDrive thumbnails,
  (b) job + image embeddings + search, (c) captions, (d) faces + people UI, (e) write-back.
  Done: see 0424–0428 (XMP import landed in (b), the merge-preserving writer in (e)).

## Agent Notes
- 2026-12-09 claude: drafted from the discussion on annotating OneDrive photos with a local LLM.
- 2026-12-09 claude: split into 0424–0428. XMP import and field provenance live in 0425 (before
  captions and faces so both can gap-fill); the merge-preserving sidecar writer lives in 0428.
  0424 is implemented first.
