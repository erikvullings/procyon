# 0538 Audio tags: view and batch-edit

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
