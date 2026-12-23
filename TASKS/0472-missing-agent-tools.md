# 0472 Missing agent tools: web search, patch, ask the person, image results

Status: done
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
- 2026-12-20 claude: implemented, in four steps.
  - `apply_patch` (`fm-agent/src/patch.rs`): `*** Begin Patch` and unified diff. Each file goes to
    `FileChanges::edit_many` (update, hunks all-or-none per file, "edit N of M" names the hunk) or
    `create` (new file), so approval, checkpoint and footprint are those of `multi_edit`/`write_file`.
    The call reports per file; one failing file does not stop the others. Hunks are found by text:
    `@@` line numbers are ignored. Delete and move are refused (no delete path in `FileChanges`).
    A hunk at the end of a file without a final newline does not match (needs the newline).
  - `ask_person` (`fm-agent/src/ask.rs`): up to four options; interrupt `Question`. Terminal:
    `TerminalInterrupt::Question`, the question is the reply (options numbered in the text), the call
    is answered at once and the person's next message is the answer. Chat: `ChatInterrupt`, the
    question ends the turn as the answer text. **Gap: no option buttons.** That needs a DTO field on
    the chat and terminal replies, `pnpm api:export`/`api:generate` and frontend work; not done.
  - `web_search`: `WebSearch` trait on `ToolContext`, SearXNG host (`agent_host/web_search.rs`).
    **Deviation:** the instance comes from `PROCYON_SEARXNG_URL`, not a setting (settings need DTO +
    api export); without it the tool is hidden. Query refused when it carries a secret. Results are
    marked as data. Only SearXNG (out of scope: other providers).
  - Image results: `ToolOutput.images` (max 4, 4 MiB each), `Message::ToolResult.images` (not saved
    with a conversation), `TurnHost::push_result_with_images`. Wire: OpenAI-compatible endpoints get
    the images as a user message after the `tool` message; Ollama as `images` on the tool message.
    `read_file` on png/jpg/webp/gif returns the image when the chat model has vision **and** native
    tool calling; otherwise a note says the model cannot see it. **Gaps:** only the chat store keeps
    images (terminal sessions keep the text); no side-model description for text-only models; no
    rendered PDF page or screenshot yet; Anthropic/Gemini wire formats arrive with 0466.
  - Tests: patch 12, ask 5, web_search 2+3, wire 1, chat 3, FolderTools 1. Friction stats are
    per tool name, so the new tools appear there without code.
- 2026-12-21 claude: `ask_person` options are buttons in the chat: `ChatReplyEventDto::Question
  { options }` is sent before the reply (which still carries the numbered prose, so the saved
  conversation reads well); the chat tab shows one button per option and sends the chosen text as
  the next message. Frontend and Rust tests added; the terminal assistant and headless runs still
  show the numbered prose.
- 2026-12-21 claude: `web_search` has a setting: `agentPermissions.webSearchUrl` (the address of
  a SearXNG instance; empty hides the tool), read by the chat and terminal assistants;
  `PROCYON_SEARXNG_URL` stays the fallback and the only source for headless runs.
- 2026-12-21 claude, review follow-up: not done, with reasons. **Deleting files in `apply_patch`**:
  `FileChanges` has no delete, and one needs an approval kind (DTO + card), a checkpoint that
  restores the file on rewind and a decision between trash and removal; that is a design to
  review, not a patch. **Side-model description of images** for text-only models: `SideModel` is
  text-only and there is no vision-capable side-model role (the image role generates pictures);
  it needs that role first. Both stay as the gaps in Status.
- 2026-12-21 claude: **`*** Delete File:` in `apply_patch` is done** (also `+++ /dev/null` in a unified
  diff). `FileChanges::delete` (default: refused) is the seam; `FolderChanges` is the host.
  - Only a small UTF-8 text file inside the working folder: a folder, a symbolic link (the link itself,
    even to a file inside the folder), a binary or large file, a document, a secret-looking name and
    `.git` or shell-startup paths are refused with a text for the model (use the file operations).
    The restriction is the design: a deletion must be undoable, and the checkpoint keeps the text.
  - Removal, not trash: `RemoveOptions::default()`. The undo is the rewind (it writes the text back
    byte for byte, not redacted, creating missing folders), and the file is re-read first, so a
    file that changed after the diff was shown is not deleted.
  - Approval: a new `ApprovalKind::Delete` / `FileApprovalKindDto::Delete` (API and eight languages);
    the card shows "Delete path? −N" and has no "this session" button. A deletion is asked every
    time, also after the person allowed edits or new files for the session; the permission policy
    (`ctx.approved`, auto-approve) can still pre-approve it, like any edit. No rule is learned from
    deletions (`generalize_call` returns none for the pseudo tool name `delete_file`).
  - Checkpoint: `FileChange::deletion`, `FileSnapshot.deleted` (serde default, old logs still load).
    A rewind restores the file; a file created at that path since is a conflict until forced.
  - A path both deleted and changed in one patch is refused (`PatchError::Conflict`). `apply_patch`
    stays an `Exclusive` edit-class tool, so `run_code` still refuses it.
  - Tests: patch parsing and the host seam (fm-agent), checkpoint rewinds, the chat flow (asked, declined,
    never granted for the session, refusals), rewind on disk, the card (vitest).
- 2026-12-22 claude: **images for models that cannot take them in a tool result** are done for a
  chat model with vision: on the text protocol `read_file` asks that model to describe the image in
  a call of its own (`agent_host/describe.rs`). `fm-cli agent --vision` says an `--endpoint` model
  sees. Checked live on oMLX: Muse-Glimmer with native tools got the image itself; Qwen4-35B on the
  text protocol got the description (Muse emits no tool call on the text protocol). Screenshots are
  images and covered. Open: a `vision` role for a chat model that cannot see, rendered PDF pages (no
  renderer in the backend).
- 2026-12-22 claude: **`vision` model role** added (Settings → Models by task, "Image understanding"):
  optional, only a profile with the vision capability, cloud use needs its own permission. It
  describes images for a chat model that cannot; without it a chat model with vision does.
  Open: rendered PDF pages.
- 2026-12-23 claude: PDF pages as pictures. `read_file` takes `page`; `sendril-agent`'s `pdf`
  feature renders it with `hayro` (pure Rust, no native library). Used by the app and `sendril`.
  The semantic worker's PDFium renderer is unchanged. Screenshots are what `read_file` does with
  any image file; there is no screen capture tool.

