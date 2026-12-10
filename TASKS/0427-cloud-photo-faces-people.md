# 0427 Faces, clusters and the people UI

Status: open
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0424, 0425

## Context
Child (d) of 0422. A vision LLM cannot know who people are; asked, it invents names. Naming needs a
separate face pipeline: detect faces, embed them, cluster them, and let the person label clusters.
Face embeddings are biometric data and stay local. Names imported from XMP (MWG face regions,
0425) are labelled seeds: they name their cluster and propagate to unnamed faces.

## Acceptance Criteria
- **Opt-in.** Face recognition needs extra models and libraries. It is a separate optional
  managed component in `fm-semantic-components`, off by default, downloaded only after the person
  turns it on, and removable (removing it deletes all face data). Nothing in 0425/0426 depends on
  it.
- **Stage 2: face detection + face embedding + clustering**, optional and separately resumable.
  Input is the reduced image from 0424, in memory. Two models: a face *detector* (RetinaFace,
  SCRFD or YuNet type) for boxes, and a face-*recognition* embedder (ArcFace type) for identity
  vectors. Whole-image embeddings (EmbeddingGemma 2, CLIP) are not used for identity, because they
  capture scene content rather than who someone is.
- **Vectors in the semantic index.** Face vectors go in their own dedicated Zvec collection
  (e.g. `faces`), with rows in the SQLite catalogue, separate from the `photos` collection
  (0425). Clustering is built on Zvec nearest-neighbour queries; Zvec does not cluster by itself.
  Use a simple, deterministic method, for example a mutual-k-nearest-neighbour graph with a
  distance threshold and union-find, or Chinese Whispers. It is incremental: a new face joins the
  cluster of its neighbours, and named faces anchor their cluster.
- **XMP names as seeds.** Regions already named by an XMP import skip naming but are still detected
  and embedded, so they join clusters and label them; names propagate to unnamed faces of the
  same cluster as suggestions. Imported names are never overwritten.
- **Local index.** Face boxes, cluster ids and names are stored under the semantic-data root with
  the existing consent rules; excluding a folder removes its faces and embeddings.
- **People UI.** List face clusters with sample crops; name, merge, split and reject clusters;
  names apply to all members. Naming is never automatic.
- **Search.** "Photos with Anna" through face labels, via the existing knowledge search.
- **Budgets.** Bounded concurrency and bytes per photo; progress counts photos.
- **Hosts.** Cluster list, edit commands and crops exposed by HTTP, Tauri and mock (spec rule 9);
  generated code regenerated, `pnpm api:check` clean.
- Tests: fake Graph server, temp roots, frontend tests for the people UI; `pnpm run lint` passes.

## Implementation Notes
- **Models (user decision 2026-12-09):**
  - Default pack: **YuNet** detector (OpenCV Zoo, MIT) + **AuraFace v1** recogniser (fal,
    Apache 2.0). Both are permissive, small and fast on CPU.
  - Optional "higher accuracy" pack: **InsightFace buffalo_l** (SCRFD + ArcFace). Its models are
    for non-commercial research only. It is never bundled; the person downloads it after
    accepting its licence in the UI.
  - Before shipping, check each licence against the LICENSE file in the original repository
    (`opencv_zoo/models/face_detection_yunet`, AuraFace model card, InsightFace model zoo) and
    record the URL and revision. The search results used so far were partly secondary sources.
  - Runtime: ONNX via the `ort` crate. This is the extra native library that makes faces opt-in.
  - Measure both packs on a sample set (wrong merges vs wrong splits, faces per second) and record
    the results.
- Crops are cut from the reduced image; do not fetch originals.

- **Split into two runs (usage limit, 2026-12-10):** (A) backend: the opt-in component
  (YuNet + AuraFace, optional buffalo_l behind licence acceptance, `ort` runtime), the face stage,
  the `faces` Zvec collection, clustering, XMP-name seeds, exclusion/0432 cleanup, service methods,
  DTOs, HTTP/Tauri/mock, generated client; (B) frontend: the People screen (clusters with crops;
  name, merge, split, reject), opt-in and licence UI, "photos with …" search, i18n, frontend tests.

## Agent Notes
- 2026-12-09 claude: split from 0422.
- 2026-12-09 claude: per user: face recognition opt-in; face vectors in a dedicated Zvec
  collection; clustering on top of Zvec neighbours.
- 2026-12-10 claude: piece A (backend) done; piece B (UI, i18n) still open.
  - Runtime: inference in `fm-semantic-worker`, behind cargo features `faces` (store, service,
    pipeline, fakes; no ONNX) and `faces-onnx` (`ort` engines: YuNet, SCRFD, ArcFace). Face
    vectors use a second `SemanticCatalog` (`faces.sqlite`) and Zvec dir `zvec-faces`, reusing
    `PhotoVectorStore` (journal, rebuild). Face id = `{photo_vector_id}-f{n}`, stable across 0432.
  - App: schema v7 in `photos/annotations.sqlite` (`faces`, `face_clusters`,
    `pending_face_deletes`); `FaceStage` after image embedding, gated off by default;
    `plan_clusters` is pure and deterministic (mutual top-8, similarity >= 0.45, union-find;
    assigned faces never move, no auto-merge). XMP regions seed names by IoU >= 0.3, never
    overwritten; cluster names reach `known_people` via `PhotoRecord.persons` (Generated).
  - Component: `fm_semantic_components::FacesComponent` (opt-in, per-user licence acceptance,
    sha256-verified install, removal erases all face data). API: `/api/v1/faces/*`,
    `/api/v1/photo-people-searches`; Tauri commands and client methods on all three adapters.
  - Licences: URLs and revisions recorded per model, all marked `verified: false` ("to verify
    against primary LICENSE files"). Model sha256 pins are `None`, so install is refused
    (`NotPinned`) until pinned.
  - Gaps: ONNX engines untested against real model files; worker does not yet load models from
    the installed pack (`InstalledFaceModels` paths not wired into `developer_bundle`); no
    signed-catalog integration; caption text not re-embedded on rename; no automatic merge
    suggestions; no accuracy measurements; worker closure changed, so the release gate needs a
    re-signed Gemma candidate.
  - Tests: `cargo nextest run -p fm-application photos::faces`, `-p fm-semantic-components`,
    `-p fm-semantic-worker --features zvec,faces face_`, frontend `faces-parity.test.ts`.
- 2026-12-10 claude (piece B): frontend done; Status stays `open` (see gaps).
  - UI: `features/photos/faces-view.ts` (`FacesManagement`, in Settings > Semantic tools > "Face recognition"): status, opt-in
    with biometric/local-only text, pack choice, licence link + accept checkbox gating `higherAccuracy`, download, `NotPinned`
    ("cannot be downloaded in this version yet", also from `installable: false`), removal confirm. People screen: virtualised
    cluster list (`calculateVisibleWindow`), sample crops via `FaceCropCache` (object URLs revoked off-screen/on remove), counts,
    unnamed state, suggestions only applied on click, name (detail view), merge (first ticked keeps its name), split, reject faces/cluster.
    State in `faces-controller.ts` (patch + client calls, re-reads clusters after each edit).
  - Search: `PhotoSearchPanel` gets a "Photos with…" mode (`searchPhotosOfPerson`); `FacesUnavailable` notice when faces are off.
    Record view: person badges from faces read "Faces" (title explains), XMP stays "XMP". `unavailableReasonKey` handles `facesUnavailable`.
  - i18n: `faces` namespace + 5 `photoAnnotation` keys in all 8 locales (+ 3 loanword allowlist entries). Mock pack `installable` now true.
  - Tests: `faces-view.test.ts`, `photo-views.test.ts`, `photo-annotation-state.test.ts`; full vitest 4541 green; tsc + biome clean.
  - Gaps keeping this `open`: piece A's (ONNX engines untested on real models; sha256 pins missing so install is refused in
    real hosts; licences `verified: false`; worker not wired to the installed pack; no accuracy measurements; no signed catalog).
    Frontend: cluster detail shows only `sampleFaceIds` (no API lists all faces of a cluster), so split/reject faces act on those;
    no browser/Tauri visual check done (only jsdom + mock client).
