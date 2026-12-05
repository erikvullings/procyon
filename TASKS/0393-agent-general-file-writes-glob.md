# 0393 General file writes, multi-edit and glob for the agent

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: 0391

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. `write_file` (`crates/fm-agent/src/file_changes.rs`) only creates new
`.md`/`.txt` files without folders; `edit_file` does single edits; there is no glob tool and no
feedback after an edit.

## Acceptance Criteria
- `write_file` creates or overwrites any file inside the sandbox (subfolders allowed), subject to policy and secret-name checks
- `multi_edit`: several edits to one file applied atomically
- `glob` tool returning matching paths (respecting ignore files)
- Optional post-edit check hook (formatter/diagnostics) reported to the model

## Implementation Notes
- Keep `FileChange` reporting (0367) and approvals (0371) for every write.

## Agent Notes
- Created from the 2026-12-05 review; not started.
- 2026-12-05 done (3 of 4 criteria; the optional post-edit check is left to 0394 hooks).
- `write_file` (`crates/fm-agent/src/file_changes.rs`): any relative path, subfolders created
  (`FileWriter::folder` via `create_directory`, AlreadyExists ok), new `overwrite: bool`. Without
  it nothing existing is overwritten (model-chosen name → numbered sibling `a-2.md` /
  `Makefile-2`; person-named → "already exists, use edit_file/multi_edit or overwrite"). With it
  `FileChanges::replace` → host reads the file, `edit::NewText::Whole`, approval as an *Edit* (diff
  before→after, fingerprint re-checked before writing); a missing file is created under the exact
  name. Content is secret-redacted as before.
- Path rules (`agent_host/write.rs::valid_path`): `/`-separated segments, no `..`/`.`/empty, no
  `.git`, no credential folders, ≤16 levels, ≤100 chars a name, no secret-looking names, no shell
  startup files (`.zshrc`, `.bash_profile`, … — a working folder may be `~`), no converted
  documents (docx/pdf…). Any extension otherwise. Size cap raised 64 → 256 KiB; per-question
  limits unchanged. Links: `FolderChanges::create_at` checks `ToolHost::footprint_path` (resolves
  symlinks for local folders) before writing, so `link/x.md` with `link → outside` is refused.
- `multi_edit {path, edits:[{old_text,new_text,replace_all?}]}` (`fm-agent/src/edit.rs`,
  `apply_edits`): applied in order in memory, all or none, one approval for the combined diff;
  errors name `edit N of M`. Max 50 edits. `FileChanges::edit_many`/`replace` have default
  refusals so other hosts (eval fixtures) keep compiling. Nested arg aliases (`old_string`) are not
  supported by the harness's schema check, so `multi_edit` takes only `old_text`/`new_text`.
- `glob {pattern, path?}` (`fm-agent/src/tools.rs`, `FileTools::glob` default refusal): in the
  read-only registry. Local host: `ignore::WalkBuilder` (gitignore/.ignore/global excludes,
  hidden files included, no link following, depth 12, `SKIPPED_FOLDERS`), `globset` with
  `literal_separator` (`*` one level, `**` any), newest first, 200 shown. Remote folders refused
  like grep. Deps: `globset` added to the workspace; `ignore` + `globset` in fm-application.
- Prompts: chat FILE_CHANGES_INTRO names multi_edit and subfolders.
- Tests: fm-agent file_changes tests (overwrite routing, multi_edit validation, all-or-none);
  host write tests (paths, folders, numbering); terminal end-to-end multi_edit, write+overwrite,
  glob with .gitignore, symlinked folder refused (unix).
- Not done: post-edit formatter/diagnostics check (belongs to 0394 lifecycle hooks; with 0392
  the model can also run the formatter itself via `exec`).
