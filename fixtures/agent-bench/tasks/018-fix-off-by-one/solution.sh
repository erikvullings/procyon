#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
sed -i.bak 's/page\*size,page\*size+size/(page-1)*size,(page-1)*size+size/' paginate.js && rm -f paginate.js.bak
