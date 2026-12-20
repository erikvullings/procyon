#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
for f in docs/*.md; do echo "- $(basename $f): $(head -1 $f | sed 's/^# //')"; done > summary.md
