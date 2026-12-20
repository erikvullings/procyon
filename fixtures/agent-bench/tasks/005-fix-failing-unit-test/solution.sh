#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
sed -i.bak "s/'_'/'-'/" slug.js && rm -f slug.js.bak
