# 0579 Collect research sources into files, and update them later

Status: open
Priority: high
Subsystem: backend, agent, cli
Depends on: 0574, 0577

## Context
The overview mode collects what named sources published in a period. That can be months of content, so it
runs as a job outside the model's context. Run again, for example every week, it brings the same files
up to date, and the index picks up the new records (0575).

## Acceptance Criteria
- `collect { sources, since, until?, folder, layout?, languages?, comments? }` creates a collection (0574) or
  updates an existing one; `collect { folder }` updates it with its saved sources and settings.
- An update starts at the last complete run of each source, with an overlap of some days for late posts.
  Duplicates are skipped. A source that failed is tried again from its own last complete point.
- The result is a short report: new, known and failed per source, the period really covered, gaps and why.
  The model never receives the collected text, only the report and the file paths.
- It runs in the background, shows progress, can be cancelled, and keeps complete records when stopped.
- Writing needs the same permission as other file changes, and stays inside the workspace.
- `sendril collect <folder>` updates without a model or an API key, with an exit code that separates "done",
  "partly failed" and "failed", so the person's own scheduler can run it weekly.
- In the app, a collection can be updated from its folder's context menu.
- Sources can be added to or removed from a collection. Removing one keeps its records unless asked.
- Sources that are not available (yt-dlp missing, Telegram off) are named before collecting starts.
- Tests with scripted sources: first run, update, overlap, failing source, cancel, both layouts, an existing
  export without `format`, an unchanged rerun that leaves the files untouched.

## Implementation Notes
- A `ResearchSource` trait in `fm-research` (`list` in a period, `read` an item), implemented by 0577, 0578 and
  0580. In the app a new `ResearchService` capability owns the job; `FileManagerService` only delegates.
- Advance a source's saved point only after its records are safely written.
- Do not touch a file without new records: a new modification time triggers an index check.
- Local folders only at first.
- No new scheduler: the 0533 automation rules already have weekly schedules (while the app runs). Check what it
  takes for a rule to start an update; outside the app, `sendril collect` runs from the system's scheduler.

## Agent Notes
- 2027-01-02 claude: planned, not started.
