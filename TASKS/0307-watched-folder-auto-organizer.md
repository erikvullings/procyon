# 0307 Watched-folder auto-organizer

Status: in_progress
Priority: high
Subsystem: backend, frontend
Depends on: none

## Context
Users love "drop files in and they file themselves away." Procyon has the pieces — VFS watching
(0020/0031), the cancellable/resumable operation engine (0035), rules/DSL parsers (0205), and a
path toward declarative recipes (0167, not built). What's missing is a *standing rule* that acts on
new arrivals automatically.

## Acceptance Criteria
- A watched-folder definition: a source directory + an ordered rule set (match by extension, size,
  age, content type, or semantic category) and an action (move/copy/trash to target, tag, set
  Spotlight comment, run a plugin).
- Setup scans the existing folder and uses the configured LLM to propose a shallow folder structure
  and per-file moves. Preview is read-only. Show the proposed destinations and unmatched files,
  let the user edit or exclude assignments, and apply only explicitly approved moves. Reuse the
  approved categories and rules for future arrivals.
- Standing rules classify completed new arrivals. Retain the original file in the watched folder
  for a configurable grace period (48 hours by default for Downloads), so Finder and native Open
  dialogs can still find it. Apply the same grace period to recent files included in initial cleanup.
  Show the pending destination and due time. Temporary aliases and symbolic links are out of scope.
- Pending filing survives restart. Pause prevents new submissions, and moves are idempotent so a
  re-arrival or restart does not double-act. Recheck file identity and destination at execution time.
- Target directories resolved through the existing location/VFS layer (local + remote providers).
- A management UI (add/pause/remove watched folders, reorder rules, dry-run preview) and clear
  failure handling (target full/unavailable → notify, don't lose the file).
- Cross-host parity; long-running evaluation is a job, never a blocking call (spec §3 layering).

## Implementation Notes
- Model watched folders as durable settings (0030) under a new `watchedFolders` key; the watcher
  subscribes to the existing event bus rather than adding a second watch mechanism.
- Reuse `OperationsCoordinator`/operation jobs for the mutations so everything stays cancellable,
  undoable (0160) and visible in the operation centre (0036).
- Design the rule DSL to be a strict subset of what 0167 recipes will expose, so recipes can later
  *include* a watched-folder trigger rather than duplicating it.
- Security: never follow symlinks blindly; targets must be within an allowed set the user configures.

## Agent Notes
- The application layer can run a cancellable, read-only initial preview through the configured
  chat model. The preview uses filenames and MIME types, and reports files outside the model
  input budget. Host exposure, approval, durable scheduling, and Settings are still open.

- The agreed Downloads workflow is implemented in **Settings → Files & operations → Automatic
  filing**. Open the source in either pane, select its named folder, preview the proposed
  structure, edit or exclude moves, then approve and save. Expand a proposed destination to
  review and reassign files and edit its description. The preview labels existing and new folders.
  The model receives filenames, MIME types, and bounded opening excerpts from supported local
  documents, including the first page of PDFs.
  Reviewed moves and future rule matches keep the original file in
  place for the configured grace period (default 48 hours). Filing is paused per watched folder,
  survives restarts, and appears in ordinary operation history with undo when available.
- The queue uses a versioned settings sidecar and the shared directory watch. It verifies the
  listed file version again before scheduling and uses no-replace moves. Destinations are
  immediate child folders on the same filesystem. Local, SFTP, WebDAV, and OneDrive are eligible
  for standing rules. Other providers, additional actions, additional rule predicates, and a
  separate dry run of deterministic rules remain open under the original ticket scope.
- Described destinations route future arrivals from bounded opening text. The active local
  Semantic model takes priority when enabled. The worker embeds excerpts as queries and destination
  descriptions as passages, without reading or writing the search index. Folder vectors are cached
  across restarts by model identity, folder name and description. The chat role handles routing
  when the Semantic embedding capability is disabled or unavailable.
  Unclear matches stay in the source folder for review. Cloud processing of automatic excerpts is
  opt-in per source. Legacy metadata rules apply when no destination has a description.
