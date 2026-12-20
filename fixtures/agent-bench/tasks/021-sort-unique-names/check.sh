#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(cat sorted.txt 2>/dev/null)" = "$(printf "Alice\nbob\nCarol\ndave")" ]
