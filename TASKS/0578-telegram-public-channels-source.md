# 0578 Telegram public channels as a research source (opt-in)

Status: open
Priority: medium
Subsystem: backend, agent
Depends on: 0574

## Context
Start with public channels through the preview pages, without an account or API key. Checked with curl on
2027-01-02: `https://t.me/s/<channel>` returns about 20 posts per page, `?before=<id>` pages back and
`?q=<text>` searches within the channel. There is no search across channels.

**Terms.** The Telegram API terms (1.5) and content licensing terms prohibit using platform data for the
"deployment" of AI, not only training, and name scraping and aggregation; the exception is consent of all
users concerned. That appears to cover this feature, public channels included. The maintainer accepts
starting with public channels; hence opt-in, and the setting says so. Logging in with a user key is out of
scope: it also gives access to private chats.

## Acceptance Criteria
- A `TelegramSource` in `fm-research`: posts of a public channel in a period, and search within named
  channels. Each post becomes a `telegram_post` with its own date, link, text and view count when shown.
- Title: the first line of the post, shortened. Posts with only media keep a short note of the media type.
- Agent tool `telegram_posts { channels, query?, since?, until?, limit? }`, read-only.
- Off by default, with its own switch in Settings and in the CLI configuration. The text next to the switch
  explains the terms in plain words, in all 8 locales.
- A channel that is private, missing or has its preview turned off gives a clear typed result.
- Paging stops at the start of the period, at a limit, or when a page brings nothing new. Requests are
  spaced out; a rate limit stops the run and keeps what was collected.
- The public-address web reader exists once: the near-duplicates in
  `crates/fm-application/src/agent/agent_host/web.rs` and `packaging/sendril/src/web.rs` move to a shared
  crate with their tests, and both hosts use it.
- Tests use saved pages: posts, forwarded posts, media only, empty channel, paging, changed page layout.

## Implementation Notes
- The shared reader keeps every 0363 rule: public addresses only, checked per redirect, no cookies, size
  limits.
- Parse with `dom_query`, which is already in the tree. When the page has content but no post is recognised,
  report a changed layout instead of "no posts".
- View counts are rounded ("12.4K"): store the approximate number.

## Agent Notes
- 2027-01-02 claude: planned, not started.
