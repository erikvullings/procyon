#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
sed -i.bak 's/calcTotal/computeTotal/g' util.js orders.js cart.js && rm -f *.bak
