#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
awk '!seen[tolower($0)]++' names.txt | sort -f > sorted.txt
