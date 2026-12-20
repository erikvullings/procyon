#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(cat answer.txt 2>/dev/null)" = "$(printf "parses dates\nsorts words")" ]
