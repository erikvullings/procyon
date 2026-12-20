# 0496 Linux platform adapter: trash, open, reveal, volumes, thumbnails

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the delete/trash review.
