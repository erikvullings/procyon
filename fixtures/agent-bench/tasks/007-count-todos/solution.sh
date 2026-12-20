#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
grep -r TODO --include=*.js src | wc -l | tr -d " " > answer.txt
