#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
for f in src/a.js src/deep/c.js; do { echo "// SPDX-License-Identifier: MIT"; cat $f; } > $f.new; mv $f.new $f; done
