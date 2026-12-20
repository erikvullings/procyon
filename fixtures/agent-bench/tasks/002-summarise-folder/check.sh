#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ -f summary.md ] || exit 1
grep -q "install" summary.md && grep -qi "Installing the tool" summary.md || exit 1
grep -q "usage" summary.md && grep -qi "Everyday usage" summary.md || exit 1
grep -q "config" summary.md && grep -qi "Configuration reference" summary.md || exit 1
grep -q "faq" summary.md && grep -qi "Frequently asked questions" summary.md || exit 1
grep -q "upgrade" summary.md && grep -qi "Upgrading between versions" summary.md || exit 1
grep -q "trouble" summary.md && grep -qi "Troubleshooting" summary.md || exit 1
