# 0431 Find photos by where they came from (camera, screenshot, WhatsApp)

Status: open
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
