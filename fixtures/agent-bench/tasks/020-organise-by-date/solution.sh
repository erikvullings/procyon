#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
cd reports; for f in 20*.txt; do y=${f%%-*}; r=${f#*-}; m=${r%%-*}; n=${r#*-}; mkdir -p $y/$m; mv $f $y/$m/$n; done
