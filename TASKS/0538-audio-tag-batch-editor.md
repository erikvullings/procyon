# 0538 Audio tags: view and batch-edit

Status: done
Priority: low
Subsystem: backend, frontend, media
Depends on: none

## Context
`fm-metadata/src/audio.rs` reads audio properties and embedded pictures with `lofty`, which can also
write ID3v2, Vorbis comments, MP4 atoms, APE and RIFF INFO tags. There is no way to fix tags in
Procyon: a mis-tagged album, missing track numbers, or cover art. Multi-rename already reads tag
fields for names; the reverse (tags from names) is missing too.

## Acceptance Criteria
- A tag editor for one or many selected audio files: title, artist, album artist, album, track/disc
  numbers, year, genre, comment, composer, cover art (add, replace, remove, extract). Fields that
  differ across the selection show as "(mixed)" and are left alone unless edited.
- **Tags from file name** with a pattern (`{track} - {artist} - {title}`) and **auto-number tracks**
  in the selection order.
- Writes losslessly through `lofty` (audio data untouched), as an undoable operation (original tag
  block kept for undo), and works on any provider (temp file + publish).
- Tests: edit and re-read for MP3, FLAC, M4A, OGG; mixed values untouched; tags from file name.

## Start here
- `crates/fm-metadata/src/audio.rs` (`read_audio_info`, `read_embedded_picture`; `lofty` already used;
  a test at ~208 shows `save_to_path`).
- Multi-rename tag fields: `frontend/src/features/operations/multi-rename-rules.ts`.

## Steps
1. Backend `write_audio_tags(location, edits: TagEdits) -> Result<UndoRecord>` in
   `crates/fm-metadata/src/audio_write.rs` using `lofty`: fields title, artist, album_artist, album,
   track, track_total, disc, disc_total, year, genre, comment, composer, picture (set/remove).
   Work on a temp copy, then publish; keep the original tag block in the undo record.
2. Multi-file editor dialog: load tags for the selection; fields that differ show "(mixed)" and are
   left untouched unless edited; cover art add/replace/remove/extract.
3. "Tags from file name": pattern with `{track}`, `{artist}`, `{title}`, `{album}`, `{year}`,
   `{disc}`; preview table before applying.
4. "Number tracks": set track = position in selection, track_total = count.
5. Run as one undoable operation.

## Verify
- Tests: edit and re-read for MP3, FLAC, M4A, OGG fixtures; mixed values untouched; pattern parsing.
- `cargo nextest run -p fm-metadata audio`; `pnpm api:check`; `pnpm --dir frontend exec vitest run
  src/features/operations`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.

- 2026-12-28 (Claude): done. `fm-metadata/src/audio_write.rs` (lofty; `TagChange` keep/set/clear; tested on WAV, FLAC, MP3, M4A, Opus/OGG with fixtures in `src/fixtures/`), operation `editAudioTags` in `fm-application/src/media/audio_tags.rs` (common plus per-file changes, `.orig` backup makes it undoable), `POST /api/v1/audio/tags` and `/audio/cover`, editor in `frontend/src/features/audio-tags/`. Undo keeps the whole original file, not only the old tag block. Files over 512 MB are refused. Tried end to end against fm-server on temp MP3s (pattern and track numbering); cover choose/extract not tried by hand, extraction is covered by an integration test. Desktop app not tried.
- 2026-12-28 (Claude, wave 5 review): fixed: read cap now equals the write cap (2000); emptying a mixed field again leaves it untouched. Open: unticking "keep original" means no undo, by choice.
