#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
[ "$(cat reports/2024/03/sales.txt 2>/dev/null)" = s ] && [ "$(cat reports/2024/03/costs.txt 2>/dev/null)" = c ] && [ "$(cat reports/2024/11/sales.txt 2>/dev/null)" = s2 ] && [ "$(cat reports/2023/12/audit.txt 2>/dev/null)" = a ] && [ "$(ls reports/*.txt 2>/dev/null | wc -l | tr -d " ")" = 0 ]
