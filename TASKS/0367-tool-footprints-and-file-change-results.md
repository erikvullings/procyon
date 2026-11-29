# 0367 Tool footprints and structured file results

Status: done
Priority: medium
Subsystem: backend, agent, frontend
Depends on: 0340, 0352

## Context

`ToolEffect` is binary: `ReadOnly` calls run concurrently, `Exclusive` calls run alone and in
order (`tool.rs`). So an agent that writes two unrelated files is serialised, and a file change is
only visible as the text the tool returned. rig-core describes what a call reads and changes as a
footprint (`Touches`, `Scope`) and publishes structured `FilesRead`/`FilesChanged` results that
stay out of the model's text. Procyon's file manager can use both: calls on disjoint paths can
run together, and the UI can show changes as diffs without parsing text. Host-only result
metadata (the rig `PublishedContext` idea) is the carrier for the second part, so the model is
not sent the diff twice.

## Acceptance Criteria
- `TypedTool` (or a companion trait) declares a footprint: `reads` and `writes` as sets of
  workspace-relative paths or `Anything`. `ToolEffect::Exclusive` is kept as the default, so an
  undeclared tool behaves as before.
- Calls in one reply run concurrently when their footprints do not conflict (a write overlaps a
  read or write of the same path or a path under it; `Anything` conflicts with all). Conflicting
  calls keep their reply order. The 0340 concurrency limit still applies.
- Paths in a footprint are normalised with the same sandbox rules as the tool that declares them
  before any conflict check (no `..` escapes, symlinks resolved, secret names refused early).
- `edit_file` (0352) and `write_file` (0338) publish a `FileChange` (path, before and after
  fingerprint, unified-diff hunks) as host-only metadata on `ToolOutput`. It is never sent to the
  model; the model sees the same short text as today.
- The host receives the `FileChange`s through `TurnEvent` or the returned turn, so the terminal
  and chat can show what changed after an approved edit, using the existing diff rendering.
- Browser and Tauri hosts behave the same; no DTO carries the internal footprint type.
- Tests: two writes to different files run concurrently; overlapping writes and a write under a
  read directory run in order; a footprint outside the sandbox is refused; host metadata does
  not appear in the model's messages.
- `pnpm run lint` and the Rust suite pass.

## Implementation Notes
- Current batch logic: `crates/fm-agent/src/turn.rs` (`run_calls`, `run_batch`, `ToolEffect`).
- Path normalisation for footprints should reuse the `FileTools` host checks, not duplicate them.
- Host metadata: add a field to `ToolOutput` (or a typed `PublishedContext`-style slot) that the
  loop strips before building messages. Keep `fm-agent` free of Procyon types: `FileChange` is a
  plain struct.
- Edit fingerprint from 0352 is reused as the before/after identity.

## Agent Notes
- 2026-11-29 claude: planned from the rig-core comparison (items 3 and 6, combined).
- 2026-11-29 claude: Related: 0340 (binary `ToolEffect` this replaces), 0352 (edit results and fingerprint reused), 0369 (argument validation, separate concern).
- 2026-11-29 claude: done. `fm-agent` gains `Footprint`/`Scope` (`footprint.rs`), `FileChange` (`change.rs`),
  `AgentTool`/`TypedTool::footprint` (default from `ToolEffect`), `FileTools::footprint_path` (lexical default,
  symlink-resolving override in the local sandbox) and `ToolOutput::changes` -> `TurnEvent::FileChanged`.
  `run_calls` batches calls whose footprints do not conflict; a refused path means the call does not run.
  `list_dir`/`read_file`/`grep` declare reads, `edit_file` declares a write.
- 2026-11-29 claude: deviation: `edit_file` and `write_file` interrupt the turn and the host writes after approval, so the
  host (not the tool) builds the `FileChange` when it writes and sends `TerminalAssistEventDto::FileChanged`; the terminal
  prints it as a coloured diff under the step line. `ToolOutput::with_change` covers tools that write themselves.
  The event only exists on the Tauri channel (the HTTP host streams no terminal-assist events), so there is no DTO parity gap.
  `write_file` is host-defined (not in `fm-agent`) and still `Exclusive`: it creates uniquely named files, no footprint.
