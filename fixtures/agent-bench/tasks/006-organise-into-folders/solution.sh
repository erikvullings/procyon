#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
mkdir images data docs; mv inbox/*.png inbox/*.jpg inbox/*.gif images/; mv inbox/*.csv inbox/*.json inbox/*.xlsx data/; mv inbox/* docs/; rmdir inbox
