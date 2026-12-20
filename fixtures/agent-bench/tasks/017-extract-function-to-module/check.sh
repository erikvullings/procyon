#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ -f lib/date.js ] && grep -q "formatDate" lib/date.js && ! grep -q "function formatDate" main.js && grep -q "require" main.js && [ "$(node main.js)" = "2024-03-05" ]
