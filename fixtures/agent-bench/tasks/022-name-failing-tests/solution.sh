#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
node test.js | grep '^FAIL' | sed 's/^FAIL \(.*\) - .*/\1/' | sort > answer.txt || true
