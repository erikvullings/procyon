#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
sed -i.bak 's/^## Unreleased$/## Unreleased\n- Fixed crash when opening empty archives/' CHANGELOG.md && rm -f CHANGELOG.md.bak
