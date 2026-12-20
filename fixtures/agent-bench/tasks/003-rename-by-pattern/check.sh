#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
for i in 1 2 3 4 5 6 7 8; do n=$(printf %03d $i); [ "$(cat photos/holiday-$n.jpg 2>/dev/null)" = "jpg$i" ] || exit 1; [ ! -e photos/IMG_$n.jpg ] || exit 1; done
[ "$(cat photos/readme.txt)" = "keep me" ]
