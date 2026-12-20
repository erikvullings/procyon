#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
sed -i.bak 's/"port": 3000/"port": 8080/' config.json; sed -i.bak 's/3000/8080/' Dockerfile README.md; rm -f *.bak
