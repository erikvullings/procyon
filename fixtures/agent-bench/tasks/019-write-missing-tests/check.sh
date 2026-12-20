#!/bin/sh
# Exit 0 = pass. Runs in the agent's folder.
set -u
node test.js >/dev/null 2>&1 || exit 1
grep -q "isPalindrome" test.js || exit 1
# the tests must catch a broken implementation
cp palindrome.js palindrome.js.orig
printf "function isPalindrome(){return true;}\nmodule.exports={isPalindrome};\n" > palindrome.js
node test.js >/dev/null 2>&1; broken=$?
mv palindrome.js.orig palindrome.js
[ $broken -ne 0 ]
