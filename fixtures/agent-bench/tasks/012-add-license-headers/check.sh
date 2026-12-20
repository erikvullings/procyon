#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
for f in src/a.js src/b.js src/deep/c.js; do [ "$(head -1 $f)" = "// SPDX-License-Identifier: MIT" ] || exit 1; [ "$(grep -c SPDX $f)" = "1" ] || exit 1; done
[ "$(sed -n 2p src/a.js)" = "const a=1;" ] && [ "$(sed -n 2p src/deep/c.js)" = "module.exports=3;" ]
