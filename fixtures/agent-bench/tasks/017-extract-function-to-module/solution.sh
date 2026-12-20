#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
mkdir lib; printf 'function formatDate(d){return d.toISOString().slice(0,10);}\nmodule.exports={formatDate};\n' > lib/date.js; printf "const {formatDate}=require('./lib/date');\nconsole.log(formatDate(new Date('2024-03-05T10:00:00Z')));\n" > main.js
