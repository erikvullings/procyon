#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
for f in photos/IMG_*.jpg; do n=$(basename $f .jpg | sed "s/IMG_//"); mv $f photos/holiday-$n.jpg; done
