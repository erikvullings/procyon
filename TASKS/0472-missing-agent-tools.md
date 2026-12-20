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

## Start here
- Tools: `crates/fm-agent/src/tools.rs`, `crates/fm-agent/src/web.rs`, `crates/fm-agent/src/edit.rs`.
- Host side: `crates/fm-application/src/agent/agent_host/web.rs`, `.../agent_host/edit.rs`.
- `crates/fm-agent/src/tool.rs`: `ToolOutput`, `ToolContext`.
- Interrupts are host-defined: `TerminalInterrupt` in
  `crates/fm-application/src/agent/terminal_assist/agent_tools.rs`; the chat host's enum is found with
  `grep -rn "Interrupt" crates/fm-application/src/agent/chat_agent.rs`.

## Steps
Four independent PRs, in this order.
1. **apply_patch**: new tool in `crates/fm-agent/src/edit.rs`. Parse unified diff (`--- a/` `+++ b/`
   `@@`) and the `*** Begin Patch` / `*** Update File:` / `*** Add File:` / `*** Delete File:` format.
   Apply per hunk with exact context match (fallback: whitespace-insensitive match). Route writes
   through the same `FileChanges` approval and checkpoint path as `write_file`. Report per hunk
   applied/failed. Tests with fixtures of both formats.
2. **ask_person**: tool with `{ question, options: [≤4 strings] }` returning a new host interrupt variant `Question { text, options }` in the chat host's interrupt
   enum (and `TerminalInterrupt` in `crates/fm-application/src/agent/terminal_assist/agent_tools.rs`). The chat UI shows the options as buttons; the answer is the call's result
   in the next turn. Test with a scripted host.
3. **web_search**: add `trait WebSearch { async fn search(&self, query, limit) -> Vec<SearchHit> }` on
   `ToolContext`. Implement SearXNG (`GET {base}/search?q=&format=json`) first; settings choose the
   provider and base URL; default "none" hides the tool. Results marked untrusted like source
   results.
4. **image results**: add `pub images: Vec<ImagePart { media_type, bytes }>` to `ToolOutput` (max
   4 MiB each). `fm-llm` sends them as image parts in tool results where the provider accepts them;
   otherwise the host adds a text note. `read_file` on `.png/.jpg/.webp` returns an image part when
   the profile has vision.

## Verify
- `cargo nextest run -p fm-agent` and `cargo nextest run -p fm-application agent`
- `pnpm --dir frontend exec vitest run src/features/chat` (ask_person UI)
- `pnpm api:check` if DTOs changed; `pnpm run lint`

## Out of scope
- Browser automation. Other search providers beyond SearXNG (later PRs).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
