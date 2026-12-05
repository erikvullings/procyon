# 0400 Custom agents and slash commands from Markdown

Status: done
Priority: low
Subsystem: backend, agent, frontend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. Skills (`SKILL.md`, notes as skills) exist, but users cannot define named
agents (prompt + tool pack + model) or reusable prompts invoked as slash commands.

## Acceptance Criteria
- Markdown files with frontmatter in the project and user config define agents (system prompt, allowed tools, model role) and commands (prompt template with arguments)
- Chat and terminal offer them via `/name` with completion
- Loaded through the existing `SkillStore` (local or remote) and frontmatter parser

## Implementation Notes
- Reuse `crates/fm-agent/src/frontmatter.rs` and `skills.rs`.

## Agent Notes
- Done, backend; chat and terminal pick it up with no frontend change. `fm-agent/src/custom.rs`: `commands/<name>.md` and `agents/<name>.md` in the siblings of every skills folder (project `.claude`/`.agents` up to the git root, then the person's home), read through the same `StoreHandle` and front-matter parser as skills (so a remote folder works). A **command** is a template: `$ARGUMENTS` or `$1`..`$9` are replaced by what follows `/name` (arguments are appended when the body has no placeholder). An **agent** is a persona: its body goes to the model as the instructions for that question, and `tools:` (comma list, `[a, b]` or space list; `allowed-tools:` also read) limits the turn to those tools (`AgentSession::limit_tools`; chat sets it before the session is made through `plan_boards::limit_tools_for_next_turn`, the terminal on its open session). Front matter keys: `name` (else the file name), `description` (else the first paragraph), `argument-hint`, `tools`. They complete after `/` in chat and terminal next to skills, with `(command [hint])` / `(agent)` in front of the description; a skill of the same name keeps the name, project beats user. A command's text goes in the question's context like a skill's, so the person's own message still shows. Limits: the `model` key is not read — the only roles are chat, embeddings and image, so an agent always uses the chat role; there are no subfolder namespaces (`dir/name`) and no per-agent permission mode; the tool limit is for one turn only (the next turn is unrestricted again, as the instructions are not repeated); a name typed that is neither skill, command nor note gets the existing "no skill called" note. Tested: discovery, precedence, templates, listing, invocation; not tried with a live model.
