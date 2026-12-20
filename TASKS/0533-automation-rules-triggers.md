# 0533 Automation rules: run recipes when something happens

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions. 0167 is the "what to do"; this task is
  the "when".
