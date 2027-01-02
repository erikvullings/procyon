# 0577 YouTube as a research source through yt-dlp

Status: open
Priority: high
Subsystem: backend, agent
Depends on: 0574

## Context
Transcripts and video search through the person's own yt-dlp. yewtube was considered and rejected: it is a
player UI that itself depends on yt-dlp, and pafy's last release is from 2019.

yt-dlp is not bundled: YouTube changes often and an old copy stops working. It recommends an external
JavaScript runtime (Deno by default) for YouTube.

## Acceptance Criteria
- A `YoutubeSource` in `fm-research`: search videos, list a channel's or playlist's videos in a period,
  read a transcript with segments, and optionally comments (off by default).
- Agent tools `video_search { query, limit, since? }` and `video_transcript { url, language?, focus? }`,
  both read-only. A long transcript is summarised with `focus`, like `web_fetch`.
- Languages: manual captions first, then automatic captions in the **original** language. Automatic
  translations are not requested: they are reported to give HTTP 429.
- yt-dlp missing: the tools stay visible and answer that it is needed, with the install command for this
  system (Homebrew, winget, pipx), and the assistant tells the person. Nothing is installed without asking.
  A missing JavaScript runtime or an outdated yt-dlp gets its own message.
- A video without captions, a private or removed video and a rate limit are distinct typed results. A rate
  limit stops the run politely and keeps what was collected.
- Comments keep their own date. When yt-dlp gives only an approximate one, `pub_date` is omitted.
- Settings: on by default in the app under the web access switch; path to yt-dlp configurable. In the
  Sendril CLI it needs `--web`.
- Tests use recorded yt-dlp output; one ignored live test.

## Implementation Notes
- Run yt-dlp directly, not through a shell, with `--ignore-config`, `--skip-download`, a timeout, bounded
  output and `--` before the URL. Accept only YouTube hosts and video ids, so a URL can be no option and
  no other site. No browser cookies.
- Read captions as `json3`, which has times. Automatic captions repeat words across events: join them
  without duplicates, and merge them into segments of some seconds.
- List first with `--flat-playlist`, then read details only for unknown ids. Flat lists may lack an
  exact date: check how to stop at the start of the period without reading a whole channel.
- Transcripts are untrusted data and marked as such, like web pages (0363).
- Automated access may conflict with YouTube's terms; document that this is the person's choice.

## Agent Notes
- 2027-01-02 claude: planned, not started.
