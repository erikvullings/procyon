#!/bin/sh
# Reference solution: proves check.sh passes. Never shown to a harness.
set -eu
cat > test.js <<'EOF'
const assert=require('node:assert');const {isPalindrome}=require('./palindrome');
assert.strictEqual(isPalindrome('Racecar'),true);
assert.strictEqual(isPalindrome('A man, a plan, a canal: Panama'),true);
assert.strictEqual(isPalindrome('hello'),false);
console.log('ok');
EOF
