# 0442 Default file manager and "Show in folder" takeover

Status: open
Priority: medium
Subsystem: desktop
Depends on: 0060

## Context
Arke and rustyfiles can become the system's file manager: Win+E, This PC, folder double-clicks
and "Show in folder" from browsers open in them, and both have a way back. This is what makes
people use a file manager every day instead of when they remember to.

## Acceptance Criteria
- Windows: an opt-in setting registers Procyon for folders (the `Folder`/`Directory` shell
  verbs) and for Win+E; turning it off, uninstalling, or `fm-desktop --restore-explorer`
  restores File Explorer exactly.
- Windows: "Show in folder" requests (`SHOpenFolderAndSelectItems` from browsers and other
  apps) open the folder in Procyon with the item selected, when enabled.
- macOS: Procyon is offered as the handler for folders (`public.folder`) where the system
  allows it, and documents what it cannot take over (Finder's own reveal, Dock).
- A single running instance receives these requests and opens a tab (or window, per
  setting); a second launch hands its arguments over and exits.
- The opt-in, the restore path and any risk are shown before enabling.

## Implementation Notes
- Single instance and argument hand-off: `tauri-plugin-single-instance` or equivalent.
- Keep registry and Launch Services writes in `fm-platform-windows` / `fm-platform-macos`.

## Agent Notes
- Never change system defaults without the user's explicit opt-in; test the restore path on a
  clean Windows VM before release.
