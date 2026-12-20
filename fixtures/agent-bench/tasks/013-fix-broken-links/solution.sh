#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
sed -i.bak 's#guide/setup.md#guide/getting-started.md#' README.md && sed -i.bak 's#(setup.md)#(getting-started.md)#' guide/faq.md && rm -f README.md.bak guide/faq.md.bak
