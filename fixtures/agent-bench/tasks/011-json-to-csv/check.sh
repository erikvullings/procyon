#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(cat users.csv 2>/dev/null | tr -d "\r")" = "$(printf "id,name,email\n1,Ada,ada@example.org\n2,Linus,linus@example.org\n3,Grace,grace@example.org")" ]
