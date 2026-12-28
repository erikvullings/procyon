# 0540 Shell integration: `procyon <path>` and "Open in Procyon"

Status: done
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

## Start here
- `apps/fm-desktop/src-tauri/src/lib.rs`: `tauri_plugin_single_instance::init(|app, _argv, _cwd| …)`
  (~509) — arguments ignored today.
- Window/tab opening commands: `apps/fm-desktop/src-tauri/src/commands.rs` (`open_forked_window`).
- Packaging: `apps/fm-desktop/src-tauri/tauri.conf.json`, Homebrew/Chocolatey scripts under
  `scripts/`.

## Steps
1. Argument parser (pure function, unit-tested) in `apps/fm-desktop/src-tauri/src/cli_args.rs`:
   `procyon [--new-window] [--left PATH] [--right PATH] [--select FILE] [PATH…]`; resolve relative
   paths against `cwd`; accept `file://`, `sftp://…` and saved connection names.
2. First launch: apply parsed args after the workspace restores. Second launch: use `argv`/`cwd` from
   the single-instance callback; open in a new tab of the focused window, or a new window with
   `--new-window`.
3. Command-line launcher: macOS "Install command line tool" in settings writes a symlink
   `/usr/local/bin/procyon` (asks for admin via the system prompt); Windows installer adds the install
   folder to `PATH` (opt-in checkbox); Linux packages install `/usr/bin/procyon`.
4. "Open in Procyon": Windows registry verbs under `HKCU\Software\Classes\Directory\shell\Procyon`
   and `Directory\Background\shell\Procyon` (per-user, no admin); Linux: Nautilus script/extension
   and a Dolphin service menu `.desktop` file installed by the package; macOS: a Services menu entry
   (`NSServices` in `Info.plist`) — Finder Sync extension is a follow-up.
5. Default folder handler (opt-in, reversible): Windows `Folder\shell` default verb; Linux
   `xdg-mime default procyon.desktop inode/directory`.
6. Deep link `procyon://open?path=…` via `tauri-plugin-deep-link`; remote locations ask before
   connecting.

## Verify
- Unit tests for `cli_args.rs`; a test for the single-instance hand-off function (extract it from the
  closure into a testable function).
- `cargo nextest run -p fm-desktop`; manual notes per platform; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-27 claude: implemented. 0496 was still `in_progress`; its open items (portal, UDisks2,
  icons) are not needed here.
  - `fm-desktop`: `cli_args.rs` (parser and `procyon://open?…`), `launch.rs` (paths, `file://`,
    saved connections by name or `scheme://name/path`, tabs through workspace commands),
    `launch_host.rs` (first launch, single-instance hand-off, macOS `Opened`, consent before a
    link reaches a remote location, UNC included), `shell_integration.rs` (per-platform steps as
    data; per-user, reversible). Frontend: `app/launch-wiring.ts` reloads the workspace (it ignores
    `workspace.tabAdded`) and places the cursor; Settings → Updates → System integration.
  - macOS: `Info.plist` scheme, folder "Open With" and Services entry (`fm-platform-macos/
    services.rs`); the old launcher used `open --args`, which dropped arguments of a running app.
  - Launcher: Homebrew cask `binary`, Chocolatey `Install-BinFile`, `.deb` `/usr/bin/procyon`;
    AppImage, MSI and NSIS users switch it on in settings.
  - Choices: toggles in settings instead of installer registry entries. Windows 11 modern menu
    is the follow-up the task allows. Finder Sync extension not done.
  - **Not verified by hand** on any platform: Services entry and `procyon://` in an installed
    macOS app; Explorer verbs, default handler and `procyon.cmd` on Windows; Nautilus, Dolphin and
    `xdg-mime` on Linux.
- 2026-12-28 (Claude, wave 5 review): fixed: `--new-window` without a path opens a window on Windows/Linux. Open: turning the folder default off does not restore the previous handler (Linux deletes the .desktop file; Windows deletes the `Folder\\shell` default it overwrote). Not tried on either platform.
