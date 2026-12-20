#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(tr -d ' \r\n' < answer.txt 2>/dev/null)" = "b.bin" ]
