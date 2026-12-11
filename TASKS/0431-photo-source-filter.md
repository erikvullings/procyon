# 0431 Find photos by where they came from (camera, screenshot, WhatsApp)

Status: done
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0425

## Context
Phone sync puts everything from the phone's camera roll on OneDrive, including images received
in WhatsApp (memes, forwarded pictures) and screenshots. The person wants to find those quickly
and delete them, without opening each photo. Most of them can be recognised from metadata alone,
without a model or a download:
- File names: Android WhatsApp uses `IMG-YYYYMMDD-WA####.jpg` / `VID-…-WA####.mp4`; screenshots
  use `Screenshot_…` / `Screenshot YYYY-MM-DD …`; folders such as `WhatsApp Images`.
- EXIF: WhatsApp strips camera make/model, exposure and GPS; a camera photo has them. Graph
  listings already carry the `photo` facet (camera make/model, date taken).
- Dimensions and size: WhatsApp recompresses to a long edge of typically 1600 or 2560 px, with
  small files.
- Content (optional, Gemma library only): EmbeddingGemma 2 zero-shot scores against labels such
  as "meme with text", "screenshot", "forwarded greeting card", using the `photos` vectors from
  0425.

## Acceptance Criteria
- Each photo in the 0425 index gets a `source` classification: `camera`, `screenshot`,
  `messaging` (WhatsApp and similar), `edited/exported`, `unknown`. Each classification stores
  the evidence that decided it (rule names), so the person can see why.
- The rules are pure and data-driven (a table of patterns and checks). They run in the 0425 job
  without a model and without downloading originals: listing, Graph facet and bounded header read
  only. The content scores are an optional extra signal that only applies when the `photos`
  vectors exist; they never override strong metadata evidence.
- A saved filter/search lists photos by source, folder and date range, newest first, with
  thumbnails (0424 previews). Multi-select works, and "select all messaging photos in this
  folder" is one action.
- Deleting goes through the existing operation engine as a normal delete job (recycle bin on
  OneDrive and locally; never permanent by default; confirmation shows the count and total size).
  Sidecars follow their photo (0432).
- The person can mark false positives ("this is mine"); the mark is stored and the photo is
  excluded from that source from then on.
- HTTP, Tauri and mock expose the classification, the filter and the mark (spec rule 9).
- Tests: a rule table with real-world name patterns (Android and iOS WhatsApp, Telegram, Signal,
  screenshots on Android, iOS, Windows and macOS), EXIF-stripped vs camera EXIF, and mixed folders
  with interleaved listing order. Lint, Rust and frontend tests pass; `pnpm api:check` clean.

## Implementation Notes
- iOS WhatsApp saves to the camera roll without the `-WA` name. There, stripped EXIF plus
  WhatsApp-typical dimensions are the main evidence. Measure the false-positive rate on a sample
  before making that rule strong.
- Keep the classifier in a pure module (fm-metadata or a small new crate) so 0425's job only
  calls it.

- **Split into two runs (usage limit, 2026-12-10):** (A) backend: the pure rule table, the
  classification in the 0425 job, optional 0433 label scores, the "this is mine" mark, the filter
  query, DTOs, HTTP/Tauri/mock, generated client; (B) frontend: the source filter with thumbnails,
  "select all messaging photos in this folder", delete through the normal confirmed delete job,
  the mark, i18n, frontend tests.

## Agent Notes
- 2026-12-09 claude: drafted at the user's request (WhatsApp photos synced to OneDrive).
- 2026-12-10 claude (piece A: backend; piece B = frontend UI remains, Status stays `open`).
  **Built.**
  - *Rule table (pure, `fm-metadata/src/photo_source.rs`, `RULE_TABLE_VERSION = 1`).*
    `classify_source(&SourceInputs) -> SourceClassification {source, evidence, decision}`;
    `read_source_signals(header) -> HeaderSignals` (EXIF camera/exposure/GPS/software + displayed
    size from the first 128 KiB). Sources `camera | screenshot | messaging | edited-exported |
    unknown`. Name/folder rows are regexes in a `const` table (`RULES`), metadata rows are code in
    `metadata_evidence`. Strong: `name-whatsapp-android` (`IMG|VID|AUD|PTT|DOC|STK-YYYYMMDD-WA####`),
    `name-whatsapp-export`, `name-telegram`, `name-signal`, `name-messenger` (`received_`,
    `FB_IMG_`), `folder-whatsapp`, `folder-messaging-app` (Telegram/Signal/Viber/Messenger/Line),
    `name-screenshot` (Android `Screenshot_...`, Windows `Screenshot (n)`/`Screenshot YYYY-MM-DD
    ...`, macOS `Screenshot ... at ...`), `name-screenshot-macos-legacy`, `name-screenshot-localised`
    (nl/de/fr/es/pt/it/pl), `name-screen-capture`, `folder-screenshots`, `exif-camera-capture`
    (make/model + exposure or GPS), `software-editor` (Photoshop, Lightroom, GIMP, Snapseed, ...).
    Weak: `name-ios-png` (`IMG_nnnn.PNG`), `device-screen-size` (phone screen resolutions, no
    camera EXIF), `name-camera`, `exif-camera-make-model`, `exif-gps`,
    `exif-stripped-messaging-edge` (JPEG, no camera/exposure/GPS, long edge 1600 or 2560),
    `messaging-small-file` (stripped JPEG, <= 700 KB and <= 0.2 B/px), `name-edited-suffix`,
    `content-messaging`/`content-screenshot` (score >= 0.30, unmeasured placeholder like 0433).
    Decision: one strong source wins; editor beats camera; strong for two sources = `unknown`
    (`Decision::Conflict`, all evidence listed: a camera photo in `WhatsApp Images` is never offered
    as messaging); weak alone = `unknown`, two weak for one source decide (`WeakCombined`). The iOS
    WhatsApp rule is therefore weak+weak (edge + small file); false-positive rate still to measure
    on a real sample before making it strong.
  - *Job (`fm-application/src/photos/source.rs`, `source_store.rs`).* `SourceStage` (id
    `photo-source`, inline, always needed): bounded header read (`read_bounded`, 128 KiB, range
    read where the provider has one; no download), listing size (`PhotoTarget.size_bytes`,
    `ListedPhoto.size_bytes`), parent folder name. Only when still not strong: the provider
    `photo_facet` (Graph: camera, GPS) and the optional content signal
    (`ContentSignalSource`, `VectorContentSignals` over 0433's `PhotoVectorService::label_scores`,
    groups messaging + screenshot, best score per group; none without vectors/E5). New
    `StageOutput::Source(SourceVerdict)`. Stored in `photo_sources` (store schema v9: source,
    evidence JSON `[{rule, strong}]`, `rule_version`, `size_bytes`); `prepare()` compares the
    fingerprint `rules-v<N>` through `reset_stage_on_new_fingerprint`, so a new table version
    re-classifies at the next job; a changed photo re-classifies through the normal stage reset.
    Wired in `capability.rs` after the embedding stage (before tags).
  - *Mark.* `photo_mine(location, source)` (own table, so re-classification never drops it):
    `mark_mine`/`unmark_mine`; applies only while the photo still has the source it was marked
    for (`SourcedPhoto.mine`); excluded from queries unless `include_mine`. Both tables cascade on
    photo delete (`forget`, exclusion) and are re-keyed in `relocate` (0432).
  - *Query.* `PhotoAnnotationStore::query_sources(&SourceFilter, &dyn PhotoConsent, offset, limit)`:
    sources (empty = all), folder (+ `recursive` via the `ancestors` table), `from_ms`/`to_ms`
    (listing mtime = `photo_times`, not EXIF date taken), newest first, one pass that also totals
    count and bytes of everything matched; folders the library does not consent to now are left
    out of page and totals. Selection = same query with limit 5000 (`truncated` flag).
  - *Hosts.* DTOs in `fm-transport-dto/src/photos.rs` (`PhotoSourceDto`, `PhotoSourceEntryDto`,
    `PhotoSourceEvidenceDto`, `PhotoSourceFilterDto`, `PhotoSourceQueryRequestDto`,
    `PhotoSourcePageDto`, `PhotoSourceSelection{Request,}Dto`, `PhotoSourceMark{Request,Response}Dto`);
    `PhotoRecordDto.source` (optional). `FileManagerService::{photos_by_source,
    select_photos_by_source, mark_photos_mine}`. HTTP `POST /api/v1/photo-source-queries`
    (`listPhotosBySource`), `/photo-source-selections` (`selectPhotosBySource`),
    `/photo-source-marks` (`markPhotosMine`); Tauri `list_photos_by_source`,
    `select_photos_by_source`, `mark_photos_mine` (both invoke lists). Client (`PhotosClient`, http,
    tauri, mock): `listPhotosBySource(filter, {offset, limit}?)`, `selectPhotosBySource(filter)`,
    `markPhotosMine(locations, mine)`; types `PhotoSource`, `PhotoSourceEntry`, `PhotoSourcePage`,
    `PhotoSourceSelection`, `PhotoSourceFilter` in `models/photos.ts`. api:export + api:generate run.
  - *Delete.* No new path: feed `selectPhotosBySource(...).locations` (or the checked entries) to
    the normal delete/trash operation; 0432 companions follow; confirmation can show `totalCount`
    and `totalSizeBytes`.
  **Tests** (`PATH="$HOME/.cargo/bin:$PATH"`): `cargo nextest run -p fm-metadata photo_source` (16:
  Android/iOS WhatsApp, Telegram, Signal, screenshots Android/iOS/Windows/macOS/localised, stripped
  vs camera EXIF, editor, conflict, content never overrides, interleaved mixed folder, header
  signals); `cargo nextest run -p fm-application photos::source` (8: job on a mixed folder with
  evidence/size/version, unchanged rerun, new rule version re-classifies, content corroborates,
  filter by source/folder/recursive/date/paging/totals, consent, mark through re-classification +
  rename + unmark + delete); `cargo nextest run -p fm-server -E 'binary(photo_routes)'`;
  `pnpm --dir frontend exec vitest run src/api/client/photos-parity.test.ts`.
  **Seams for piece B.** Filter UI: `listPhotosBySource` pages with thumbnails via `getThumbnail`
  on `entry.location`; evidence for a "why?" tooltip is `entry.evidence[].rule` (+ `strong`; map
  rule names to i18n); "select all messaging photos in this folder" = `selectPhotosBySource({
  sources: ['messaging'], folder, recursive })`; delete = existing confirmed delete operation with
  `totalCount`/`totalSizeBytes`; false positive = `markPhotosMine(locations, true)`; `entry.mine`
  is only true with `includeMine`. A photo record's `source` shows in the info panel.
  **Gaps.** (1) The photo-facet path (Graph camera/GPS when still undecided) has no test against
  the fake Graph; the stage code path is exercised only for local photos. (2) The date filter uses
  the listing's modification time, not EXIF/facet date taken. (3) Thresholds (edge/size/content
  0.30) are unmeasured placeholders. (4) Mark is stored for the source at the time of marking.
- 2026-12-10 claude (piece B: frontend; Status `done`). **Built.** Third mode "By source" in the
  Photos panel of the knowledge search pane (`photo-search-panel.ts`; reached via the "Photos"
  toggle). Controller `photo-source-controller.ts` (filter -> `listPhotosBySource` pages of 100,
  `selectPhotosBySource` for "Select all messaging photos in this folder" / "Select all matching",
  `markPhotosMine` + undo, delete hand-off); view `photo-source-view.ts` (source chips, folder =
  active folder + recursive toggle, date range, include-mine toggle, count + total size summary,
  selection count + size, truncation alert, virtualised thumbnail grid (`visibleRows`, only rows in
  view are rendered, loads the next page near the end), per-tile source badge + "Why?" evidence
  list with rule names mapped to i18n text (`photoSource.r_*`, unknown rule shows its raw name)).
  Photo record view shows the source with evidence (`record.source`). Delete: the pane's
  `onDeletePhotos` -> `context.trashPhotos` -> `opsController.trash(locations)`: the normal
  confirmed recycle-bin job, 0432 companions named in the confirmation; list refreshes after the
  job is submitted, plus a Refresh button. i18n group `photoSource` in all 8 locales. No folder
  context action (the panel is the entry point). Tests: `photo-source-view.test.ts` (query from
  filter, paging offset, select-all with truncation, exact-location delete hand-off + refresh, mark
  mine hide/undo, virtualisation, evidence text, record view). Deviations: the delete confirmation
  is the generic one (names photos + sidecars); count and total size are shown in the selection
  summary beside the button, not inside the dialog. Rule thresholds remain unmeasured (piece A gap).
