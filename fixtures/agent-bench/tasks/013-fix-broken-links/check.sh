#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
! grep -rq "setup.md" . || exit 1
grep -q "guide/getting-started.md" README.md && grep -q "(getting-started.md)" guide/faq.md
