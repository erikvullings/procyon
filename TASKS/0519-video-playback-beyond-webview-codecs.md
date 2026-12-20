# 0519 Video playback beyond the web view's codecs, with subtitles

Status: open
Priority: medium
Subsystem: backend, frontend, media
Depends on: none

## Context
The viewer plays what the web view can decode. `.mkv` always goes to an external player
(`loadVideo` in `file-viewer-controller.ts`). AVI and WMV don't play. HEVC plays only where the
platform has a licensed decoder (macOS yes; Windows only with the HEVC extension; Linux mostly not).
External subtitles (`.srt`, `.vtt` next to the video) and embedded subtitle or audio tracks can't be
chosen. Most MKV files hold H.264 or HEVC video with AAC/AC-3/Opus audio, so a remux (no re-encoding)
to fragmented MP4 would make many of them playable.

## Acceptance Criteria
- MKV/WebM/AVI/MOV whose codecs the web view supports are remuxed on the fly to fragmented MP4 by the
  backend (pure-Rust demux/mux where available) and streamed with range support. No re-encoding.
- When a codec is unsupported, the viewer says which one and offers the external player; optionally
  uses a system `ffmpeg` if the person enables it, to transcode audio only (e.g. AC-3 → AAC).
- Subtitles: sidecar `.srt`/`.vtt`/`.ass` (converted to WebVTT) and embedded text tracks, selectable;
  audio track selection for multi-track files.
- Codec support is detected per host at startup (`MediaSource.isTypeSupported`) and drives the
  choice, so the HTTP and Tauri hosts behave the same where their web views can.
- Tests: an H.264/AAC MKV fixture plays as fMP4 in the HTTP runtime; an SRT sidecar shows as a
  track.

## Agent Notes
- 2026-12-20 claude: drafted from the preview/viewer review.
