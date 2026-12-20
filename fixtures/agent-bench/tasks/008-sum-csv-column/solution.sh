#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
awk -F, 'NR>1{s+=$3}END{print s}' sales.csv > answer.txt
