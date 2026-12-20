#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
node test.js >/dev/null 2>&1 || exit 1
grep -q "hello-world" test.js && grep -q "many-spaces" test.js
