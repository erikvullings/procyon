# 0410 Lessons store: learn from recoveries, scored by outcome

Status: done
Priority: medium
Subsystem: backend, agent, frontend, semantic
Depends on: 0408

## Context
Idea 3 of the self-improvement set (0408–0411). This is a lightweight version of Reflexion and
of the "reflect, write a skill, rerun" loop, without the rerun. Reflection runs only at moments
where the signals already show a mistake. It produces a single-line lesson, not a full skill.
Each lesson's effect is measured on real turns afterwards, and lessons that do not help are
retired.

Trigger moments:
1. **Recovery**: within one turn, a tool call fails (0408 `ToolError`, `SchemaRejected`,
   `PolicyDenied`) and a later call of the same tool succeeds.
2. **Explicit**: the person chooses "Remember this" on an answer or step, optionally with a
   correction in their own words.

Lessons are Markdown notes, so the person can read, edit and delete them. They are indexed like
the 0358 session records and given to the model on demand, within a fixed budget.

## Acceptance Criteria
- At a trigger, a side-model call (the `SideModel` seam used by `summarize_file`) receives only:
  the tool name, the failing arguments with content-bearing fields removed (`content`,
  `new_text`, and so on), the error category and text, the successful call's arguments
  (same filtering), and for explicit lessons the person's words. It returns
  `{ when, do, tool? }` under a structured output schema (0368). It never sees file contents,
  fetched pages or tool results: **this is the poisoning guard**, because the agent reads
  untrusted files.
- A lesson is stored as `lessons/<slug>.md` in the notes folder, with frontmatter: `when`, `do`,
  `tool`, `status` (`proposed` | `active` | `retired`), `source` (`recovery` | `person`),
  `created`, `uses`, `successes`. This writer is opt-in, like `SessionRecords` (0358), and
  disabled by default.
- New recovery lessons start as `proposed`. A setting "Activate learned lessons automatically"
  (off by default) lets them start as `active`. Lessons from the person start as `active`.
  Near-duplicates (same tool, high similarity of `when`) are merged instead of added.
- At turn start, an `OnPrompt` hook injects at most K active lessons (default 5, at most ~400
  tokens). They are ranked by tool overlap with the registry and by similarity to the prompt
  (semantic search when the library is available, keyword match otherwise). Lessons are framed
  as hints, not instructions.
- Outcome scoring: for each turn with injected lessons, the 0408 signals decide `success` (the
  turn ended in `answer` with no `RepeatedCall` and no error of the lesson's tool). After a
  minimum number of uses (default 10), a lesson whose success rate falls below that tool's
  baseline rate is set to `retired`. A total cap (default 100 active lessons) retires the
  least-used.
- A Settings → Assistant list shows lessons with their status and stats, and actions to
  activate, edit (opens the note), retire and delete. It is available in both hosts.
- Tests: trigger detection on a scripted recovery turn; argument filtering removes content fields;
  dedup merge; injection budget; retirement rule; the writer stays inert while disabled.
- `pnpm run lint` and the relevant Rust and frontend tests pass; `pnpm api:check` clean.

## Implementation Notes
- Signals: 0408. Hooks: `crates/fm-agent/src/hooks.rs` (`on_prompt` → `OnPrompt::Note`,
  `on_turn_end`). Side model: `summarize.rs`. Structured output: 0368.
- Storage and indexing: `NotesService` and `SessionRecords` (0358); notes as virtual skills in
  `skills.rs` (`NoteSkill`). Consider whether lessons should be a `NoteKind` variant.
- The lesson logic belongs in a new `fm-application` capability (e.g. `agent/lessons.rs`), not
  in `FileManagerService`. The pure parts (trigger detection, argument filtering, ranking, scoring
  rule) belong in `fm-agent`, so they stay testable without hosts.
- 0411 can later gate `proposed` → `active` offline ("keep if not worse") instead of relying on
  live scoring alone.

## Agent Notes
- 2026-12-07 claude: drafted from the self-improvement discussion (see 0408 Agent Notes).
- 2026-12-09 claude (implementation in three pieces by Sonnet sub-agents, reviewed):
  - fm-agent `lessons.rs` (pure, layer 0): `Lesson` + front matter, `LessonDraft` + schema,
    `detect_recoveries` (last failure before the first later success of the same tool, one per tool
    per turn), `filter_arguments` (content fields removed at any depth, strings > 200 chars
    replaced, depth > 6 cut; `path`/`url`/`command` kept), `ReflectionRequest` (no field for
    results or file content; error text redacted and cut), `find_duplicate`/`merge` (same tool,
    Jaccard of `when` ≥ 0.6; retired lessons count, so they are not relearned), `select_lessons`
    (K=5, 400 tokens, hints framing), `turn_succeeded`/`record_outcome`, `ToolBaseline`,
    `retire_if_worse` (min 10 uses, strictly below baseline), `enforce_cap` (100, least-used then
    oldest). 24 tests.
  - fm-application `agent/lessons.rs`: `Lessons` capability; `lessons/<slug>.md` in the notes
    folder (temp+rename, `-2` slug suffixes, person's body text kept on rewrite); baselines in a
    versioned `agent-lesson-baselines.json`; `LessonsHook` (`OnPrompt::Note`) installed by
    `AgentSession` for chat and terminal; reflection and scoring run after the turn in the
    background (at most 2 recoveries reflected per turn). Settings `agent_lessons` and
    `agent_lessons_auto_activate`, both off. Endpoints `GET/POST /api/v1/agent/lessons`,
    `PUT …/{id}/status`, `DELETE …/{id}` (note to trash), Tauri commands with the same DTOs.
    18 tests, including the end-to-end poisoning guard (a file's content and tool results never
    reach the side-model prompt) and the inert-while-disabled test.
  - Frontend: Settings → Assistant `AgentLessonsPanel` (two switches, list with status, source,
    uses, success rate; activate, retire, edit opens the note, delete with confirmation);
    "Remember this" on assistant replies (inline form, sends only the person's words and an
    optional tool); terminal `/remember <words>`; strings in all 8 locales. 18 tests.
  - Deviations, accepted: (1) `fm-cli`/headless runs get no lessons, like 0408/0409 keep
    headless runs reproducible; (2) the reflection uses the text path of 0368 (schema in the
    prompt, JSON parsed back) because `SideModel` is text-only, not `run_structured_turn`;
    (3) injection ranks by keyword overlap only — no semantic score, so a chat turn never starts
    the semantic worker; (4) "Remember this" sits on whole answers, not on individual steps
    (steps carry no tool name; the form's optional tool field covers it), and is an inline form,
    not a modal; (5) an explicit lesson with no usable model is stored directly from the person's
    words; a person lesson that duplicates a retired one reactivates it; (6) a tool lesson's
    `uses` count only turns that called its tool (no evidence otherwise).
