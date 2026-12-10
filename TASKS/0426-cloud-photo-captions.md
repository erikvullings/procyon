# 0426 Photo captions with the vision LLM

Status: open
Priority: medium
Subsystem: backend, semantic
Depends on: 0424, 0425

## Context
Child (c) of 0422. A local vision model describes each photo that has no description yet. Captions,
embedded with the existing text model (E5), search better on specifics than image embeddings.
`fm-llm` already sends images (`LlmImageAttachment`, `crates/fm-llm/src/request.rs`) to Ollama and
OpenAI-style endpoints.

## Acceptance Criteria
- **Stage 3: caption** by the configured vision LLM role, optional and separately resumable. Input
  is the reduced image from 0424, in memory. The prompt includes the date and location from the
  Graph photo facet and the labelled names of detected faces when 0427 has them. The model is
  never asked who someone is.
- **Gap filling.** A photo whose description was imported from XMP (0425) is skipped; no model call.
  A generated caption never overwrites an `xmp` one; source is recorded as `generated`.
- **Prioritisation.** Favourites first, then newest.
- **Search.** Captions are searchable through the existing knowledge search (embedded with E5, plus
  text match).
- **Budgets.** Bounded concurrency and one model call at a time per configured role limit; bytes
  per photo bounded; progress counts captions and shows estimated remaining time.
- **Hosts.** Stage toggle, progress and results exposed by HTTP, Tauri and mock; generated code
  regenerated, `pnpm api:check` clean.
- Tests with a fake LLM and fake Graph server; `pnpm run lint` and relevant tests pass.

## Implementation Notes
- Use `fm-knowledge`'s `KnowledgeLlm` seam; do not call providers directly.
- No default caption model before measuring on a sample set; record the licence.

## Agent Notes
- 2026-12-09 claude: split from 0422.
- 2026-12-10 claude: implemented; Status stays `open` for one criterion (E5 embedding of captions,
  see deviations 1).
  **Built.**
  - `fm-application/src/photos/caption.rs`: `CaptionStage` (id `caption`, `deferred()`, needed only
    while `record.description` is empty, so XMP-described photos get zero calls),
    `PhotoCaptionModel` seam (`ready` = no photo is read until a usable model exists; `caption`),
    `LlmCaptionModel` over the `KnowledgeLlm` seam (profile via `VisionProfileSource`, impl for
    `LlmProfileService` = chat role through `resolve_role`, which enforces policy and the remote
    endpoint's consent; vision via `supports_vision`, cached 60 s; one call at a time (semaphore),
    180 s timeout per call, cancellation; `ReplyFormat::Json`, `fm_agent::extract_json_object`
    parse, description/tags cleaned and bounded; unparseable reply = recorded failure, retried next
    run), reduced image 1024 px through `read_reduced_image_bounded` (in memory, <= 960 KiB).
    Prompt: date taken, GPS and camera from the new provider `photo_facet`, plus names from
    `known_people(record)`; system prompt forbids naming anyone not listed. No file name or path.
  - `fm-vfs`: `PhotoFacet` + `FileSystemProvider::photo_facet` (default `Ok(None)`); OneDrive reads
    the Graph `photo`/`location` facets of the item; fixture `set_photo_facet`.
  - Rating: `PhotoAnnotations.rating` (`xmp:Rating` 1-5), `PhotoField::Rating`,
    `PhotoRecord.rating`/`is_favourite()` (>= 4 stars), stored with the xmp fields.
  - Job: `AnnotationStage::deferred()`; deferred stages run after the walk (`run_deferred`), photos
    sorted favourites first then newest (listing mtime), `deferred_concurrency` 1, plus photos of
    earlier runs the walk did not reach (`store.unfinished_photos`, so an unchanged OneDrive
    library with a change feed still owes its captions: separately resumable). `PhotoJobOptions
    { captions }` (off by default) via `start_with`/`estimate_with`; `run_stage` extracted from
    `process_photo`. Progress `deferred_pending`; during the phase photos/hour and ETA follow the
    deferred stage's mean (this job's timing, else earlier jobs').
  - Typed reasons `NeedsVisionModel` (no chat model / no vision) and `RemoteModelNeedsConsent`
    (code + DTO + i18n); reported once, stage skipped, nothing sent, photos not failed.
  - Search: `PhotoAnnotationStore::search_annotations` (all words, case-insensitive on description,
    tags, hierarchical tags, persons), `PhotoVectorService::search_annotations` (consent at query
    time), `fuse_photo_hits` (RRF) merged in `search`; an E5 library now returns caption/keyword
    hits (the `photoSearchUnavailable` rejection remains only when there is no text hit either;
    message reworded in 8 locales).
  - Hosts: DTO `PhotoRootRequestDto.captions` (default false), `PhotoJobProgressDto.captionsPending`,
    two new `PhotoUnavailableReasonDto` values; OpenAPI + Orval regenerated; HTTP and Tauri pass the
    DTO (no handler change); mock client estimates/runs with captions; `PhotosClient.estimatePhotoJob/
    startPhotoJob(root, { captions }, signal)`. Panel: captions checkbox with model notice
    (re-estimates on toggle), pending captions line, reason notices; strings in en nl de fr es it pt pl.
  **Tests.** `PATH="$HOME/.cargo/bin:$PATH"`: `cargo nextest run -p fm-metadata xmp_import` (rating);
  `-p fm-vfs-onedrive` (`photo_facet_reports_...`); `-p fm-application photos::` (130): new
  `photos/caption_tests.rs` (reply parsing incl. fenced/garbage/empty, prompt content, no vision /
  no consent = zero calls, ConsentRequired from the endpoint, one call at a time + timeout,
  cancellation, `known_people`, XMP-described photo = zero calls and generated provenance, captions
  option off = zero calls, ordering with interleaved favourites/ages, XMP person names in prompt,
  unavailable reasons reported once while XMP still imports, bad reply retried next run, resume
  after a run without captions, OneDrive unchanged library + facet in prompt, caption/keyword search,
  RRF fusion) and `job.rs` (deferred-phase ETA maths). Frontend: `photo-annotation-controller`,
  `photo-annotation-state`, `photo-views`, `photos-parity` tests.
  **Deviations / gaps.**
  1. *Captions are not embedded with E5 into the document index* (criterion "searchable through the
     existing knowledge search, embedded with E5 plus text match"): only text match is built.
     The document index keys documents by occurrence ids resolved to enrolled-root sources, and has
     no delete-document API; a synthetic caption document would be orphaned by exclusion and
     reconciliation. Needs a worker-side text vector per opaque photo id (protocol change, like
     `PHOTO_VECTORS`) or a delete-document capability. Captions are text-searchable in the Photos
     mode of the knowledge search (E5 and Gemma libraries); not in document evidence search.
  2. "Newest" = listing modification time, not date taken (reading the facet for every photo
     before ordering would be one Graph request per photo); the facet date is used in the prompt.
  3. The model is the chat role's *profile* model (`KnowledgeLlm::generate` takes a profile id), not
     the role's own model override. Local providers have no `photo_facet` (no date/place in the
     prompt for local files); a favourite is a rating of 4+ stars (Graph has no favourite flag).
  4. Text search folds case for ASCII only (SQLite `lower`). No default caption model chosen.
  **Seam for 0427.** Labelled faces: `known_people(record)` already merges `record.persons` and the
  names of `record.faces`; once 0427 stores cluster labels as named face regions (or persons), they
  reach the prompt unchanged. A caption stage placed after the face stage needs no change because
  deferred stages run after all inline stages.
