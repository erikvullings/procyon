#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
node test.js >/dev/null 2>&1 && grep -q "paginate(xs,3,2)" test.js
