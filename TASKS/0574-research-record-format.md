# 0574 Research records: one JSONL format, layouts and safe updates

Status: done
Priority: high
Subsystem: backend, agent
Depends on: 0455

## Context
Maintainer (2027-01-02): the assistants are used for web and social media research, in two modes:
a **topic** (what is said about X) and an **overview** (what do these channels and sites discuss in
this period). Collected content goes to JSONL, so it can be indexed, searched and reviewed. An
overview is rerun, e.g. weekly, and must update the existing files.

The format follows the maintainer's existing YouTube export (306,167 records: 2,318 transcripts and
303,849 comments, 586 MB), with its problems fixed, all measured on that file:
- the full `channel` object is repeated in every record: over half of the bytes (`text`: about 14%);
- `pub_date` of a comment equals `created`, the scrape time, so a comment timeline is wrong;
- transcripts have no timestamps, so a passage cannot link to its moment in the video.

This task is the format and its files only; sources are 0577, 0578 and 0580, the job is 0579.

## Acceptance Criteria
- A new crate (`crates/fm-research`, no dependency on `fm-application`, Axum or Tauri, usable by the
  app and by `packaging/sendril`) with a typed `ResearchRecord`, one per line:
  `{"format":"research/1","id","type","title","text","url","language","channel":{"name","title","type"},"pub_date","created","parentId","viewsCount","likesCount","commentsCount","segments":[[seconds,"text"]]}`.
  - `type`: `youtube_captions`, `youtube_comment`, `telegram_post`, `web_article`.
  - Key names are those of the existing export, so the same index mapping fits both.
  - Absent values are omitted. `pub_date` and `created` are Unix seconds; an unknown `pub_date` is
    omitted and never replaced by the collection time.
  - `id` is stable: derived from the type and the source's own id (video, comment, post) or the
    canonical URL, so collecting twice gives the same id.
- The extension stays `.jsonl`; `format` identifies a research record.
- A **collection** is a folder with the JSONL files, `channels.json` (description, subscribers and
  other channel details, once per channel) and `collection.json` (format version, sources, layout,
  languages, comments on/off, last run per source).
- Two layouts, chosen per collection: `per-source` (default: one file per channel or site) and
  `combined` (`records.jsonl`). An explicit convert operation changes the layout without losing or
  duplicating records.
- Updating appends and never rewrites: existing bytes stay identical, and a record whose id is
  already present is skipped. Known ids come from the files, not only from `collection.json`, so a
  lost or stale state file causes no duplicates.
- An existing export without `format` can be updated too. Its ids are not ours, so duplicates are
  also recognised by `type` + `url` for videos, posts and articles, and by `url` + text for comments.
- An interrupted write leaves the file usable: an incomplete last line is detected before appending.
  Two writers cannot append to the same file at once.
- Tests: round trip, omitted values, stable ids, append keeps the prefix byte-identical, rerun adds
  nothing, lost state file, legacy records, interrupted line, concurrent writers, layout conversion
  both ways.

## Implementation Notes
- Edited posts and changed view counts: the first version stays (append-only). Revisions would need
  a rule for which version the index shows; leave them out until someone needs them.
- `per-source` is the default because a weekly append then touches small files, and one channel can be
  removed, shared or indexed alone. File names come from the channel id or host, made safe for Windows.
- Keep only ids (or their hashes) in memory while scanning; the files can be hundreds of MB.
- An incomplete last line may be valid JSON without its newline: complete it. Truncate only what does
  not parse, and report it.
- `packaging/sendril` takes its crates as dependencies, so follow the naming and publishing of
  `sendril-agent` / `sendril-mcp` (task 0542).

## Agent Notes
- 2027-01-02 claude: planned, not started.
- 2027-01-02 claude: done. Crate `sendril-research` in `crates/fm-research` (layer 1, no workspace
  dependencies, blocking file access). `ResearchRecord`; `Collection` (read) and `CollectionWriter`
  (holds the folder's lock `.research.lock`; `append`, `set_source`, `set_channel`, `convert_layout`).
  - Dedupe: 16-byte digests of ids from every `*.jsonl` in the folder. Records without `format` also count
    by type + canonical address (comments: + text). `canonical_url` drops tracking parameters and unifies
    the forms of a YouTube video and of a Telegram post.
  - Per-source names: `youtube-<title>-<channel id>.jsonl` (kept when the title changes),
    `telegram-<name>.jsonl`, `web-<host>.jsonl`. `CollectionSettings.file` lets the combined layout append to
    an existing export.
  - Converting copies lines as they are and keeps exactly equal lines once, so it can be repeated after an
    interruption. It leaves `.jsonl` files without known record types alone.
  - Verified: 16 tests (`cargo nextest run -p sendril-research`) on macOS, layering tests, clippy. The 586 MB
    export (306,167 records) opens in 1.0 s in a release build (ignored test, `RESEARCH_EXPORT`).
  - Limits: lines over 16 MiB are not looked into for ids, and stop a layout conversion with an error.
    Not run on Windows or Linux yet (CI).
