# 0575 Index only the new records of a JSONL file that grew

Status: open
Priority: high
Subsystem: backend, semantic
Depends on: 0455, 0574

## Context
A weekly update (0574, 0579) appends records to an indexed JSONL file. Only the new ones should be
processed. Today every window of the file is processed again, as read in the code (not measured):

- The host splits the file into windows of at most 4 MiB or 10,000 lines and feeds **all** of them
  when the file changed (`ingest_jsonl_windows`, `crates/fm-knowledge/src/semantic_indexing.rs`).
- The worker skips a window whose signature is already published, but `ingest_signature`
  (`crates/fm-semantic-worker/src/ingestion/coordinator.rs`) includes `modified_at_ms`, which changes
  with every append, and `window.count`, which changes when a window is added. So no window matches.
- Vectors are cached by chunk content, so unchanged text should not be embedded again, but it is
  converted, chunked and published as a new generation.

Also, `semantic_library/service.rs` rejects a field mapping on a recursive root, so a folder of
per-channel files cannot be indexed with the right fields.

## Acceptance Criteria
- After appending to an indexed file, only the last window of the old version and any new windows are
  converted and published. Unchanged earlier windows keep their generation.
- This holds when the append adds a window, and for files with and without a mapping.
- A changed earlier record, a changed mapping and a shortened file still give correct results: no stale
  and no missing records. Stale windows are still pruned when the current windows are skipped.
- Upgrading does not silently re-index existing libraries; if one pass is unavoidable, say so in the
  Agent Notes with its measured cost.
- A record with `"format":"research/1"` gets a built-in mapping without a dialog, also in a recursively
  enrolled folder: title, body (`text`), source (`channel.title`), reference (`url`), date (`pub_date`),
  with `type` and `language` as category facets. `segments` is never indexed as text.
- A mapping chosen by the person still wins over the built-in one.
- Tests count converted windows and published generations, not only search results: append within the
  last window, append that adds a window, touch without change, edit in the first window, truncation,
  and a folder with two research files.

## Implementation Notes
- The modification time is stored with the records (`DerivedRecord.modified_at_ms`), so leaving it out
  of a window's signature leaves an older value on skipped windows. Decide whether that is right for a
  window (its bytes did not change) or update the stored value without a new generation.
- `count` is needed for pruning, not for what a window contains.
- The host still reads and hashes the whole file to find the change. That is acceptable; skipping the
  prefix is a later optimisation and only if measured to matter.
- Labels and themes are built on the index: check that task 0485's incremental labelling sees only the
  new chunks.
- This changes the `fm-semantic-worker` closure, so the next release needs a re-signed Gemma candidate.
- Measure before and after on a large JSONL file with one appended record, and record both.

## Agent Notes
- 2027-01-02 claude: planned, not started.
