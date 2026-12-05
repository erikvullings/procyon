# 0400 Custom agents and slash commands from Markdown

Status: open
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
- Created from the 2026-12-05 review; not started.
