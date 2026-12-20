#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(cat CHANGELOG.md)" = "$(printf "# Changelog\n\n## Unreleased\n- Fixed crash when opening empty archives\n- Added dark theme\n\n## 1.2.0\n- Added search")" ]
