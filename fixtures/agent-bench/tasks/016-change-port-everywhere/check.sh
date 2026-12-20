#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
grep -q '"port": 8080' config.json && grep -q '"timeoutMs": 3000' config.json && grep -q "EXPOSE 8080" Dockerfile && grep -q "localhost:8080" README.md && ! grep -q "3000" Dockerfile README.md
