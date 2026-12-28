# 0519 Video playback beyond the web view's codecs, with subtitles

Status: done (code complete and verified; some files wait to be committed with task 0453, see Agent Notes)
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

## Start here
- `frontend/src/features/preview/file-viewer-controller.ts` (`loadVideo`; MKV → external player
  ~1160–1185).
- Media serving with ranges: `crates/fm-application/src/media/` and the server media route.

## Steps
1. At startup record codec support with `MediaSource.isTypeSupported` for H.264, HEVC, VP9, AV1, AAC,
   Opus, AC-3 in MP4/WebM containers.
2. Backend demux: read MKV/WebM (`matroska-demuxer` or similar), AVI (simple RIFF parser) and MOV/MP4
   (`mp4` crate); report tracks (codec, language, kind).
3. If the video codec and an audio codec are supported, remux to fragmented MP4 on the fly (`mp4`
   writer with `moof`/`mdat` fragments of ~2 s), served with byte ranges by fragment index.
4. Unsupported codec: the viewer names it and offers the external player; with the setting
   "use system ffmpeg" and ffmpeg on `PATH`, transcode audio only (AC-3/DTS → AAC) and copy video.
5. Subtitles: sidecar `.srt`/`.vtt`/`.ass` next to the file (same base name, optional language
   suffix) converted to WebVTT; embedded text tracks extracted to WebVTT; a track menu. Audio track
   menu for multi-track files.

## Verify
- Fixtures: H.264/AAC MKV plays via fMP4 in the HTTP runtime test; SRT sidecar appears as a track.
- `cargo nextest run -p fm-application media`; `pnpm --dir frontend exec vitest run
  src/features/preview`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the preview/viewer review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: implemented.
  - `fm-metadata/src/remux/`: own bounded MKV/WebM, AVI and MP4/MOV demuxers and fMP4 muxer (no new
    dependencies). `fm-application/src/media/video/`: description, sidecar/embedded subtitles,
    segments, opt-in ffmpeg audio conversion (AC-3, E-AC-3, DTS, MP3). Setting
    `useSystemFfmpeg`, off by default.
  - Routes `/api/v1/video/describe`, `/api/v1/video/subtitle`, `/api/v1/media/video-segment`;
    Tauri commands and `procyon-media` query form.
  - Delivery is Media Source Extensions fed with the initialization segment and fragments by index
    (`Range` honoured on the HTTP route).
  - Checked in Chromium 156: H.264/AAC (MKV, MP4) and VP9/Opus play to the end. It refuses
    MP3 and AC-3 in MP4, so those need the ffmpeg setting.
  - Limits: fragmented source MP4 is not repackaged; H.264 with B-frames in AVI is reported
    unsupported (AVI stores no display times); picture subtitles (PGS, VobSub) are not offered;
    converted audio may have gaps under 25 ms at fragment edges.
  - Not tested: WKWebView/WebView2/WebKitGTK playback in the desktop app, large real-world files,
    remote providers, Windows/Linux.
