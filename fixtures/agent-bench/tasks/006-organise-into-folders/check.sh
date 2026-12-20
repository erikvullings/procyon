#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
for f in a.png b.jpg g.gif; do [ -f images/$f ] || exit 1; done
for f in c.csv d.json i.xlsx; do [ -f data/$f ] || exit 1; done
for f in e.pdf f.md h.txt; do [ -f docs/$f ] || exit 1; done
[ -z "$(ls inbox 2>/dev/null)" ]
