#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(cat .env.example 2>/dev/null)" = "$(printf "# Database\nDB_HOST=\nDB_PASSWORD=\n# Mail\nSMTP_TOKEN=\nDEBUG=")" ] && grep -q hunter2 .env
