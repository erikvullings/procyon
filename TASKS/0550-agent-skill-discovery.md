# 0550 Skill discovery: hint, matching, find_skill, slash-only skills

Status: done
Priority: medium
Subsystem: agent, cli
Depends on: none

## Context
The system prompt lists skill names and descriptions (at most 40 in 6 KiB, `catalog_section`); a
body is loaded with `read_skill`. Skills past the cap can only be found through the error for a
wrong name (first 20 names). Procyon adds a "may match this request" note per turn
(`ranked_hint`); sendril never calls it. That matcher counts any word of three letters or more, as
a substring, so "the" or "and" match nearly every description.

## Acceptance Criteria
- `sendril run` and `chat` add the hint after the history; the system prompt stays unchanged
  between turns (prompt cache, task 0465).
- Matching ignores common words and matches whole words.
- A `find_skill(query?)` tool searches all skills, offered when the list was cut.
- A skill with `disable-model-invocation: true` is not listed, hinted or readable by the model;
  `/name` still loads it.
- A config setting can turn the list off (for small local models); the default lists.

## Implementation Notes
- `crates/fm-agent/src/skills.rs`, `skill_tools.rs`; `packaging/sendril/src/session.rs`, `config.rs`.
- Procyon shares the harness: the matching change and new tool apply there too.
- Decided: do not list only matched skills; word matching misses synonyms.

## Agent Notes
- 2026-12-23 claude: done (`skills.rs`, `skill_tools.rs`, `find_skill` hidden unless the catalogue
  is cut; sendril `skill_list`). `read_skill_file` still reads a slash-only skill's files, so that
  one the person invoked works. Matching is whole words with a trailing `s` dropped, English stop
  words only.
- 2026-12-23 claude: review by a second agent: `read_skill_file` returned a slash-only skill's body.
  Now refused unless the person invoked the skill (`SkillCatalogue::invoke`), which replaces the
  note above. Also fixed: matching of `-es` plurals, and the hint as a second user message.
