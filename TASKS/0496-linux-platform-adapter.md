# 0496 Linux platform adapter: trash, open, reveal, volumes, thumbnails

Status: in-progress
Priority: high
Subsystem: desktop, platform, backend
Depends on: none

## Context
Linux release builds exist, but the desktop host uses `LinuxDesktopPlatformAdapter`, which only
implements the file clipboard; `fm-server` on Linux uses `FallbackPlatformAdapter`, which
implements nothing. So on Linux:
- **Trash is unavailable.** Delete can only be permanent, the most dangerous default a file manager
  can have.
- Open with the default application, reveal in the system file manager, open terminal here,
  mounted volumes and their free space, extended attributes and file icons are all missing.

## Acceptance Criteria
- An `fm-platform-linux` crate (or module) with:
  - Trash per the freedesktop Trash spec: `$XDG_DATA_HOME/Trash` for the home volume,
    `$topdir/.Trash/$uid` or `.Trash-$uid` on other volumes, `.trashinfo` files, restore and
    "empty trash" support; or `gio trash` / the `org.freedesktop.portal.Trash` portal when present.
  - Open with default application and "Open with…" via the OpenURI portal, falling back to
    `xdg-open`/`gio open`.
  - Reveal via `org.freedesktop.FileManager1.ShowItems` over D-Bus, falling back to opening the
    folder.
  - Mounted volumes from `/proc/self/mountinfo` (filtering pseudo filesystems) with `statvfs`
    capacity, plus UDisks2 for removable media and eject.
  - Extended attributes (`user.*`) through `xattr`.
  - File icons from the icon theme (freedesktop icon spec).
- `fm-server` on Linux uses the same adapter.
- Capability flags match what is implemented (the existing capability test pattern).
- Manual test notes for GNOME and KDE in the task; automated tests for the trash layout in a temp
  `XDG_DATA_HOME`.

## Start here
- Trait: `crates/fm-platform/src/adapter.rs` (`PlatformAdapter`).
- Reference implementations: `crates/fm-platform-macos/src/lib.rs`, `crates/fm-platform-windows/src/lib.rs`.
- Linux today: `apps/fm-desktop/src-tauri/src/linux_clipboard.rs` (`LinuxDesktopPlatformAdapter`,
  clipboard only); `crates/fm-platform/src/fallback.rs`; server: `apps/fm-server/src/platform.rs`.

## Steps
One PR per capability, trash first.
1. Create crate `crates/fm-platform-linux` (add to the workspace and the architecture test's layer
   list next to the macOS/Windows crates). Move the clipboard code in from `linux_clipboard.rs`.
2. Trash (freedesktop Trash spec 1.0): home trash `$XDG_DATA_HOME/Trash/{files,info}`; other volumes
   `$topdir/.Trash/$uid` (only if `.Trash` exists, is not a symlink and has the sticky bit) else
   `$topdir/.Trash-$uid`. Write `info/<name>.trashinfo` (`Path=` percent-encoded absolute path,
   `DeletionDate=YYYY-MM-DDThh:mm:ss`) before moving. Name clashes get ` (2)` suffixes. Implement
   restore and list. Tests in a temp `XDG_DATA_HOME`.
3. Open with default app: D-Bus `org.freedesktop.portal.OpenURI.OpenFile` via `zbus`; fall back to
   `xdg-open`. "Open with…": portal with `ask: true`.
4. Reveal: D-Bus `org.freedesktop.FileManager1.ShowItems`; fall back to opening the parent folder.
5. Volumes: parse `/proc/self/mountinfo`, drop pseudo filesystems (proc, sysfs, tmpfs, cgroup*,
   overlay, squashfs, devpts, …), `statvfs` for capacity; UDisks2 over D-Bus for removable flag and
   eject.
6. Xattrs (`user.*`) with the `xattr` crate. Icons: look up the icon theme name via
   `gio`'s content-type mapping is out of scope; use the MIME icon names from shared-mime-info
   (`/usr/share/mime/generic-icons`).
7. Use the adapter in both `fm-desktop` (Linux) and `fm-server` (Linux).
8. Capabilities reported match what is implemented (extend the existing capability test).

## Verify
- `cargo nextest run -p fm-platform-linux` (Linux CI)
- `cargo nextest run -p fm-desktop`, `-p fm-server`
- Manual: GNOME and KDE checklist in Agent Notes (trash visible in the system trash, restore works).
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the delete/trash review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **partial.** New crate `fm-platform-linux` (layer 2) with `LinuxPlatformAdapter`:
  - Trash per freedesktop spec 1.0 (`trash.rs`): home trash, `$top/.Trash/$uid` (sticky, non-symlink
    only) and `$top/.Trash-$uid`, `.trashinfo` written before the move, ` (2)` numbering, restore
    that never replaces, relative `Path=` resolution. 8 unit tests in a temp dir (run on macOS).
  - Volumes from `/proc/self/mountinfo` (pseudo filesystems and system prefixes dropped, octal
    escapes decoded) and `statvfs` capacity via `rustix`.
  - Open: `xdg-open`, fallback `gio open`. Reveal: `gdbus … FileManager1.ShowItems`, fallback open
    parent. Terminal: configured command, else `x-terminal-emulator`, gnome-terminal, konsole, …
  - Used by `fm-server` (Linux) and by `fm-desktop`'s `LinuxDesktopPlatformAdapter`, which keeps
    the clipboard and delegates the rest. Capabilities: TRASH, OPEN_WITH_DEFAULT_APPLICATION,
    REVEAL_IN_FILE_MANAGER, OPEN_TERMINAL, MOUNTED_VOLUMES, VOLUME_CAPACITY.
  - Checked: `cargo nextest run -p fm-platform-linux` (macOS host), `cargo check` for
    x86_64-unknown-linux-gnu of the crate. **Not compiled on Linux:** the `fm-server` and
    `fm-desktop` wiring (C deps block cross-checking) — Linux CI must confirm.
  - **Not done:** OpenURI portal and "Open with…" chooser (still falls back to the default app),
    zbus (shelling to `gdbus`/`xdg-open` instead), UDisks2 removable flag and eject, xattrs,
    icon-theme icons, empty-trash/list-trash API, trash on a volume with no writable top dir
    (errors instead of copying to the home trash), manual GNOME/KDE checklist.
- 2026-12-20 claude: review notes, open: `restore` is check-then-rename (race could replace a
  file created in between); `volume_top` uses `st_dev` so bind mounts/btrfs subvolumes can pick the
  wrong top directory; non-UTF-8 names cannot be trashed; the clipboard was not moved into the new
  crate (it stays in `fm-desktop`, which composes the two).
- 2026-12-20 claude: review notes closed:
  - `restore` is now atomic on Linux (`renameat2` with `RENAME_NOREPLACE`); other Unix keeps the
    check-then-rename. The `x86_64-unknown-linux-gnu` build of the crate passes, the NOREPLACE path
    itself has not run on Linux.
  - `volume_top` picks the deepest mount point from `/proc/self/mountinfo` (right for bind mounts
    and subvolumes); `st_dev` walking only when the mount table is unreadable.
  - Non-UTF-8 names are trashed, recorded (percent-encoded bytes) and restored; the test skips
    where the filesystem refuses such names (macOS).
  - List and empty trash: `Trash::{list, list_in, empty, empty_in}` over the home trash and every
    mounted volume's trash, orphaned records included; `LinuxPlatformAdapter::{list_trash,
    empty_trash}`. They are **not on `PlatformAdapter`** and no API or UI calls them: that needs a
    trait method, DTOs and a "Trash" view, a task of its own.
  - **Not done:** the OpenURI portal and "Open with…" chooser (needs `zbus` fd passing; the default
    app opens instead), UDisks2 removable flag and eject, xattrs (`user.*`; the trait has only
    Finder tags and Spotlight comment), icon-theme icons, copying to the home trash when a volume's
    top directory is not writable (it errors; deleting without a trash stays the user's choice),
    moving the clipboard into the crate.
  - **Manual checklist (GNOME and KDE, not run):** 1. Delete a file in Procyon: it is in the system
    trash (Nautilus Trash / Dolphin trash:/) with its original path. 2. Restore it from the system
    trash: it returns. 3. Trash a file from a USB stick: it lands in `.Trash-$uid` on that stick,
    not the home trash. 4. Delete two files with the same name: both survive as `name` and `name (2)`.
    5. Reveal in file manager selects the file. 6. Open with default application opens the
    registered app. 7. Open terminal here opens in the folder. 8. Volumes list shows the USB stick
    with free space and not `/proc`, `/sys`, snaps.
- 2026-12-22 claude: the manual checklist is now a CI step (`scripts/test-linux-desktop.sh`,
  `fm-platform-linux/tests/desktop_session.rs`): gio and trash-cli read and restore what Procyon
  trashes, duplicates survive, a second volume gets its own `.Trash-$uid`, the volume list, reveal
  (a stand-in `FileManager1` service checks the D-Bus call, not the on-screen selection), open and
  terminal. trash-cli stands in for Dolphin; no KDE or GNOME session runs. In a local Ubuntu
  container all pass except the second volume (a bind mount there, which gio refuses); CI mounts
  an image and has not run it yet.
- 2026-12-30 claude: open items built, **not yet run on a Linux desktop**:
  - "Open with…" (OpenURI portal, `ask: true`, file descriptor; falls back to the default app),
    UDisks2 eject over zbus, MIME icons from the icon theme (SVG rendered, external references
    off), `user.xdg.comment` as the comment field, and a Trash view (command palette "Show Trash":
    list, restore, empty after confirmation; HTTP, Tauri and mock; accessible roots enforced).
  - Trash hardening: symlinked volume trash is neither used, listed nor purged; volume records
    cannot name a place outside their volume.
  - The desktop CI step never ran because `Rust (ubuntu-latest)` failed earlier on an unused test
    import (`media/image_codecs.rs`); fixed. It still has not run.
  - Checked on macOS: unit tests, and clippy of `fm-platform-linux` for x86_64-unknown-linux-gnu.
    **Never compiled:** the Linux-only wiring in `fm-server` and `fm-desktop`. **Never run:** the
    portal, UDisks2 and `desktop_session.rs` (three tests added).
  - Deviations: "Open" still uses `xdg-open`/`gio` (the portal may show a chooser); emptying the
    trash is one blocking request, not a job; no Finder-tag equivalent.
  - Manual additions (GNOME and KDE, not run): "Open with…" shows the chooser; eject a USB stick;
    file list shows theme icons; a comment set in Procyon is visible to `getfattr`; restore and
    empty from Procyon's Trash view.
- 2026-12-31 claude: status kept in-progress. Landed: `820e69ce` (Open with chooser, eject, theme icons, Trash view), `2154fb77` (refuse planted trash folders and records). Open: GNOME and KDE manual checks, not run.
