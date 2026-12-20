#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(ls photos | tr "\n" " ")" = "a1.txt b1.txt b2.txt " ]
