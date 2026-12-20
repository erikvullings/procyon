#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
node -e "const u=require('./users.json');console.log(['id,name,email',...u.map(x=>[x.id,x.name,x.email].join(','))].join('\n'))" > users.csv
