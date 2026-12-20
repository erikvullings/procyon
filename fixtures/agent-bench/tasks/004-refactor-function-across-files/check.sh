#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
! grep -rq calcTotal --include=*.js . || exit 1
grep -q "function computeTotal" util.js || exit 1
[ "$(node main.js)" = "6 9" ]
