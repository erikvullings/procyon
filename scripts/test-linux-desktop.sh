#!/usr/bin/env bash
# Runs the Linux adapter's desktop tests (task 0496) in a private D-Bus session.
#
# The volume must be a file system of its own, such as a mounted image: `gio` refuses to trash
# on bind mounts. xdg-open only looks up applications with DISPLAY set; no X server is needed.
# Needs: gvfs-daemons gvfs-backends libglib2.0-bin trash-cli xdg-utils python3-gi dbus
#        shared-mime-info adwaita-icon-theme
# Usage: scripts/test-linux-desktop.sh <mount point of a second, writable volume>
set -euo pipefail

volume=${1:?usage: test-linux-desktop.sh <mount point of a second, writable volume>}
# Under HOME, so it shares a filesystem with a real home trash.
root=$(mktemp -d "${HOME}/.procyon-desktop-test.XXXXXX")
trap 'rm -rf "${root}"' EXIT
mkdir -p "${root}/data" "${root}/config" "${root}/runtime"
chmod 700 "${root}/runtime"

PROCYON_TEST_LINUX_DESKTOP="${root}" \
PROCYON_TEST_LINUX_VOLUME="${volume}" \
XDG_DATA_HOME="${root}/data" \
XDG_CONFIG_HOME="${root}/config" \
XDG_RUNTIME_DIR="${root}/runtime" \
DISPLAY="${DISPLAY:-:99}" \
  dbus-run-session -- cargo test -p fm-platform-linux --test desktop_session -- --test-threads=1
