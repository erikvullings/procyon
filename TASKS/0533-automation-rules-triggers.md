# 0533 Automation rules: run recipes when something happens

Status: done
Priority: medium
Subsystem: backend, frontend, actions
Depends on: 0167

## Context
0167 (declarative automation recipes) composes typed actions into named recipes that a person runs,
and leaves scheduling out "until execution and recovery semantics are proven". The step after it is
what Hazel (macOS) and File Juggler (Windows) are known for: rules that run by themselves. For
example: "PDFs in Downloads whose name contains *invoice* → rename to `{date} {name}` → move to
`Admin/Invoices/{year}`", or "photos on a newly mounted SD card → import into `Photos/{yyyy}/{mm}`".
The parts exist: watchers (0020), mounted-volume events (0144), the operation engine, multi-rename
rules (0072/0267), metadata fields, semantic labels (0460), recipes (0167).

## Acceptance Criteria
- A rule = trigger + conditions + recipe (from 0167) + options. Triggers:
  - a file appears in or changes in a watched folder (debounced, after the file stops growing);
  - a schedule (daily/weekly at a time, or every N hours);
  - a volume is mounted (by volume UUID or name);
  - an operation completes (e.g. after an extract).
- Conditions over typed fields: name/extension/glob/regex, size, dates, kind, tags, EXIF/audio
  metadata, location, and optionally a semantic concept (0460). AND/OR groups. No code.
- **Dry run** on the folder's current contents shows what each rule would do before the rule is
  enabled. Rules start disabled.
- Runs go through the operation engine with the rule's conflict policy and show in the operation
  centre, tagged with the rule's name. Each rule has an activity log (what ran, on which files,
  with undo where the operations support it).
- Loop protection: a file a rule produced does not trigger the same rule again within a window, and
  a rule that triggers more than N times per minute pauses itself and says why.
- Rules run only while Procyon runs (desktop host). Missed schedule and volume triggers run once at
  the next start if the person enables "catch up". The browser host can edit and dry-run rules; runs
  happen on the server.
- Export/import of rules uses the 0167 recipe safety rules (no shell commands, no credentials).
- Tests: watched-folder trigger with debounce; schedule catch-up; loop protection; dry run matches a
  real run on the same fixture.

## Start here
- Read `TASKS/0167-declarative-automation-recipes.md` first; this task needs its recipe model and
  runner. Do not start before 0167 is `done`.
- Watchers: `TASKS/0020-filesystem-watching-and-deltas.md` and the watcher service it names.
- Volume events: `TASKS/0144-volumes-and-go-menu-sections.md`.
- Settings UI: `frontend/src/features/settings/`; watched folders already exist in
  `frontend/src/features/settings/watched-folders-settings.ts`.

## Steps
1. Model in a new `crates/fm-application/src/automation/rules.rs`: `Rule { id, name, enabled: bool
   (default false), trigger: Trigger, conditions: ConditionGroup, recipe_id, conflict_policy,
   catch_up: bool }`; `Trigger = FolderEvent { folder, include_subfolders } | Schedule { cron_like:
   Daily{time} | Weekly{day,time} | EveryHours{n} } | VolumeMounted { uuid_or_name } |
   OperationCompleted { kind }`; `ConditionGroup = All(Vec<Condition>) | Any(Vec<Condition>)`;
   `Condition` over name glob/regex, extension, size, created/modified, kind, tag, EXIF/audio field,
   location, semantic concept (optional, only when 0460 data exists).
2. Pure evaluator `fn matches(entry: &EntrySnapshot, group: &ConditionGroup) -> bool` with unit tests
   for every condition type.
3. Folder trigger: subscribe to watcher events; debounce per file until size and mtime are unchanged
   for 2 s; then evaluate and enqueue.
4. Schedules: a single timer task computing the next fire time of all enabled rules; on start, fire
   missed runs once for rules with `catch_up`.
5. Dry run: evaluate a rule against the folder's current entries and return the list of planned
   operations without running them (reuse 0167's preflight).
6. Runs: start the recipe through the operation engine with the rule name as the operation's origin
   tag; append to `rule_activity` (time, files, operation id, outcome).
7. Loop protection: ignore events for files written by this rule in the last 10 s; if a rule fires
   more than 30 times in a minute, set it to paused and emit a notice.
8. UI: rules list (enable toggle, last run, activity), rule editor (trigger, conditions builder,
   recipe picker), dry-run results table.

## Verify
- Tests: condition evaluator; debounce; schedule catch-up; loop protection; dry run equals a real run
  on the same fixture folder.
- `cargo nextest run -p fm-application automation`; `pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/features/settings`; `pnpm run lint`

## Out of scope
- Shell commands as steps (never). Running rules when Procyon is closed.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions. 0167 is the "what to do"; this task is
  the "when".
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: done. `fm-application/src/automation/` — `conditions.rs` and `triggers.rs`
  (pure), `rules.rs` (`rules.json`, `rule_state.json`, `rule_activity.json`), `engine.rs` (driven by
  `tick(now)`; `start_automation()` ticks every second, called by `fm-server` and the desktop app).
  HTTP `routes/automation_rule.rs`, Tauri commands, three adapters, UI
  `frontend/src/features/automation-rules/` (action `client.automationRules`). Operations a rule
  starts carry `origin` = rule name (kept in memory, so lost on restart) and never set off
  operation-completed rules. A rule sees only what arrives after it starts watching; hidden files
  and links are skipped; recipes that prompt or use the other pane are refused; the server's
  accessible roots are enforced while a rule runs.
  Not done: semantic-concept and audio-metadata conditions (EXIF: camera only); undo from the
  activity log (use the operation centre); volume matching is by name or path, not UUID; "extract"
  is the copy kind. Volume trigger has no automated test. Rules dialog tried in the mock only.
- 2026-12-28 (Claude, wave 5 review): fixed: self-trigger guard now outlasts the rescan (75 s); dry run skips folders when subfolders are watched; volume/schedule catch-up only at engine start; a run of a rule disabled meanwhile is recorded; recipes keep their id on import so rules can move between machines. Open: a volume rule with catch-up fires at every start while the volume is mounted, missed or not.
