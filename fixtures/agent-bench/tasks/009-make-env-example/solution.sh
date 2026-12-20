#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
sed 's/=.*/=/' .env > .env.example
