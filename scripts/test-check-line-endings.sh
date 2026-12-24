#!/usr/bin/env bash
# Checks scripts/check-line-endings.sh in a temporary git repository (#311): LF files pass,
# a CRLF file and a mixed file are named, a file marked binary or -text is left alone.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tool="$here/check-line-endings.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0
check() { if ! eval "$2"; then echo "FAIL: $1"; fail=1; else echo "ok:   $1"; fi; }

cd "$work" || exit 1
git init -q .
git config user.email test@example.invalid
git config user.name test
git config core.autocrlf false
printf 'a.bin binary\nb.dat -text\n' > .gitattributes
printf 'one\ntwo\n' > lf.txt
printf 'one\r\ntwo\r\n' > crlf.txt
printf 'one\ntwo\r\nthree\n' > mixed.txt
printf 'one\r\ntwo\r\n' > a.bin
printf 'one\r\ntwo\r\n' > b.dat
git add lf.txt .gitattributes a.bin b.dat
out=$("$tool"); code=$?
check "LF, binary and -text files pass" '[ $code -eq 0 ]'
git add crlf.txt mixed.txt
out=$("$tool"); code=$?
check "exit code 1 with CRLF and mixed files" '[ $code -eq 1 ]'
check "names the CRLF file" 'grep -qx "CRLF line endings in the index: crlf.txt" <<< "$out"'
check "names the mixed file" 'grep -qx "CRLF line endings in the index: mixed.txt" <<< "$out"'
check "does not name the LF file" '! grep -q "index: lf.txt" <<< "$out"'
check "does not name the binary files" '! grep -Eq "a.bin|b.dat" <<< "$out"'
check "says how to fix it" 'grep -q "^Fix: " <<< "$out"'
exit $fail
