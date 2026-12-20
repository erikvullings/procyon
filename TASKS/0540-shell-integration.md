# 0540 Shell integration: `procyon <path>` and "Open in Procyon"

Status: open
Priority: medium
Subsystem: desktop, platform
Depends on: 0496

## Context
Procyon uses the Tauri single-instance plugin, but the second launch's arguments are ignored
(`tauri_plugin_single_instance::init(|app, _argv, _cwd| …)` in `lib.rs` only focuses or opens a
window). So running Procyon with a folder from a terminal, a script or another app cannot open that
folder. Finder, Explorer, Nautilus and Dolphin have no "Open in Procyon" entry. On Windows and Linux,
a file manager can be registered as the handler for folders, so "Show in folder" from other apps
opens it.

## Acceptance Criteria
- Command line: `procyon [--new-window] [--left PATH] [--right PATH] [PATH…] [--select FILE]`.
  Paths and `file://`/`sftp://`/saved-connection URLs are accepted. A running instance opens them in
  a new tab of the focused window (or a new window with `--new-window`), using `argv` and `cwd` from
  the single-instance callback.
- A small `procyon` launcher installed on `PATH` (Homebrew and Chocolatey packages, Linux packages;
  "Install command line tool" in settings on macOS).
- "Open in Procyon" in the system file manager: a macOS Finder Sync or Services entry, a Windows
  Explorer context-menu verb (classic registry verb for folders and background; the Windows 11 modern
  menu via a sparse package as a follow-up), and Nautilus/Dolphin actions (`.desktop` service menus).
- Optional "Make Procyon the default for folders" on Windows (`Folder`/`Directory` shell verbs) and
  Linux (`inode/directory` MIME default), reversible, never done silently.
- A `procyon://open?path=…` deep link for other apps, with the same parsing and a confirmation for
  remote locations.
- Tests for argument parsing and the single-instance hand-off; manual notes per platform.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
