# 0472 Missing agent tools: web search, patch, ask the person, image results

Status: open
Priority: medium
Subsystem: backend, agent, frontend
Depends on: none

## Context
Compared with MiniMax Code and gptme, the built-in tools lack:
- **`web_search`.** Only `web_fetch` exists, so the model must already know a URL.
- **`apply_patch`.** `edit_file`/`multi_edit` work per file by exact match. Models trained on
  Codex-style harnesses write unified or `*** Begin Patch` diffs across several files; 0423
  (dialects) needs a target to map them to.
- **Asking the person.** Interrupts exist for approvals and drafts, but the model cannot ask a
  clarifying question with choices; it guesses or ends the turn with a question in prose.
- **Images as tool results.** `ToolOutput` and `Message::ToolResult` are text only. A vision model
  cannot look at a screenshot, a photo the person points at, or a PDF page, although Procyon renders
  all three.

## Acceptance Criteria
- `web_search` through a host `WebSearch` capability on `ToolContext` (provider chosen in settings:
  SearXNG URL, Brave, Kagi, none). Same consent and network policy as `web_fetch`; results are
  marked untrusted like source results.
- `apply_patch` accepting unified diff and the `*** Begin Patch` format; goes through the same
  `FileChanges` approval, checkpoint and footprint path as `write_file`; partial failure reports
  per hunk.
- `ask_person` returning a host interrupt with a question and up to four options; the answer comes
  back as the call's result in the next turn.
- `ToolOutput` gains image parts (bytes + media type, bounded size). Native endpoints that accept
  images in tool results get them; others get a note plus a description from the side model.
  `read_file` on an image or a rendered PDF page returns an image part when the profile has vision.
- Each tool has tests and an entry in the friction stats (0408).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
